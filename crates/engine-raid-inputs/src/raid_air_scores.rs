
use engine_native_memory::{
    Memory,
    cpdx_array::Array,
    memory::{PosternLayout, RecordField, RecordLayout, RecordSources, postern_fields},
    read,
    walk::{Buffer, Outcome},
};
use engine_native::cgame_state;
use engine_native_air::cstrategic_air;
use engine_native_parts::cstrategic_region;
use engine_sites::Rva;
use std::sync::Arc;

mod menu;
pub use menu::{Contribution, Menu};

const SCORES: usize = 0xe0;
const STRIDE: usize = 0xa0;
const IMPACT: usize = 0x18;
const FRIENDLY_MISSIONS: usize = 0x28;
const ENEMY_MISSIONS: usize = 0x2a;
const ENTRY: usize = ENEMY_MISSIONS + 2;
const AIR_SPOTTING_SCALE: usize = 0x80;
pub const COMBAT_DELAY_RVA: Rva = Rva(0x033e_0bbc);
const HOUR_EPOCH: i32 = 43_800_000;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Row {
    pub country: u32,
    pub region: u32,
    pub slot: u32,
    pub friendly: i64,
    pub enemy: i64,
    pub impact: i64,
    pub friendly_missions: u16,
    pub enemy_missions: u16,
    pub air_spotting_scale: Option<i64>,
    pub menu: Option<Arc<Menu>>,
    menu_bytes: u32,
}

impl Row {
    fn assign(&mut self, values: &Row, menu: Option<&Arc<Menu>>, menu_bytes: u32) {
        self.country = values.country;
        self.region = values.region;
        self.slot = values.slot;
        self.friendly = values.friendly;
        self.enemy = values.enemy;
        self.impact = values.impact;
        self.friendly_missions = values.friendly_missions;
        self.enemy_missions = values.enemy_missions;
        self.air_spotting_scale = values.air_spotting_scale;
        self.menu_bytes = menu_bytes;
        match (self.menu.as_ref(), menu) {
            (Some(kept), Some(menu)) if Arc::ptr_eq(kept, menu) => {}
            (None, None) => {}
            _ => self.menu = menu.cloned(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Region {
    id: u32,
    phase: i32,
    present: bool,
    provinces: bool,
}

impl Region {
    fn updated(self, slot: usize, phase: i32) -> bool {
        slot != 0 && self.provinces && self.phase == phase
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Country {
    canonical_slot: u32,
    id: u32,
    address: usize,
    data: usize,
    rows: usize,
}

#[derive(Default)]
pub struct Held {
    hour: Option<i32>,
    period: i32,
    regions: Vec<Region>,
    region_len: usize,
    countries: Vec<Country>,
    country_len: usize,
    rows: Vec<Row>,
    row_len: usize,
    next_regions: Vec<Region>,
    next_countries: Vec<Country>,
    slots: Vec<u32>,
    token: Option<u64>,
    zero: Option<Arc<Menu>>,
    menu_scratch: menu::Scratch,
    menu_bytes: usize,
}

impl Held {
    pub fn invalidate(&mut self) {
        self.hour = None;
    }

    pub fn certify(&mut self, token: Option<u64>) {
        if token.is_none() || token != self.token {
            self.hour = None;
        }
        self.token = token;
    }

    pub fn grow(&mut self, regions: usize, countries: usize, rows: usize) -> std::io::Result<()> {
        for list in [&mut self.regions, &mut self.next_regions] {
            let len = list.len().max(regions);
            crate::allocation::resize(list, len, Region::default())?;
        }
        for list in [&mut self.countries, &mut self.next_countries] {
            let len = list.len().max(countries);
            crate::allocation::resize(list, len, Country::default())?;
        }
        let len = self.slots.len().max(regions);
        crate::allocation::resize(&mut self.slots, len, 0)?;
        let len = self.rows.len().max(rows);
        crate::allocation::resize_default(&mut self.rows, len)?;
        Ok(())
    }

    pub fn allocated_bytes(&self) -> usize {
        (self.regions.capacity() + self.next_regions.capacity()) * size_of::<Region>()
            + (self.countries.capacity() + self.next_countries.capacity()) * size_of::<Country>()
            + self.slots.capacity() * size_of::<u32>()
            + self.rows.capacity() * size_of::<Row>()
            + self.menu_bytes
            + self.zero.as_ref().map_or(0, |menu| menu.allocated_bytes())
            + self.menu_scratch.allocated_bytes()
    }
}

pub struct Walk {
    pub outcome: Outcome,
    pub regions: usize,
    pub countries: usize,
    pub full: bool,
}

pub fn walk(
    memory: &impl Memory,
    base: usize,
    game: usize,
    hour: i32,
    held: &mut Held,
    output: &mut Vec<Row>,
) -> Walk {
    let mut walk = Walk {
        outcome: Outcome::Rows { len: 0 },
        regions: 0,
        countries: 0,
        full: true,
    };
    let result = read_table(memory, base, game, hour, held, output, &mut walk).and_then(|result| {
        Buffer::Growing(&mut held.rows).ensure(result.0)?;
        Ok(result)
    });
    walk.outcome = match result {
        Ok((len, period)) => {
            let mut menu_bytes = 0;
            for (kept, row) in held.rows[..len].iter_mut().zip(&output[..len]) {
                kept.assign(row, row.menu.as_ref(), row.menu_bytes);
                menu_bytes += row.menu_bytes as usize;
            }
            let stale = held.row_len.max(len);
            for row in &mut held.rows[len..stale] {
                row.menu = None;
            }
            held.menu_bytes = menu_bytes;
            held.row_len = len;
            std::mem::swap(&mut held.regions, &mut held.next_regions);
            std::mem::swap(&mut held.countries, &mut held.next_countries);
            held.region_len = walk.regions;
            held.country_len = walk.countries;
            held.period = period;
            held.hour = Some(hour);
            Outcome::Rows { len }
        }
        Err(reason) => {
            held.hour = None;
            Outcome::Unavailable { reason }
        }
    };
    walk
}

fn read_table(
    memory: &impl Memory,
    base: usize,
    game: usize,
    hour: i32,
    held: &mut Held,
    output: &mut Vec<Row>,
    walk: &mut Walk,
) -> Result<(usize, i32), &'static str> {
    let delay = engine_sites::at(base, COMBAT_DELAY_RVA)
        .and_then(|at| read::<i32>(memory, at))
        .ok_or("air combat delay define unreadable")?;
    let period = delay.wrapping_add(delay);
    let phase = hour
        .wrapping_sub(HOUR_EPOCH)
        .checked_rem(period)
        .ok_or("air combat delay define has no phase period")?;
    let roster = game
        .checked_add(cgame_state::STRATEGIC_REGIONS)
        .and_then(|at| Array::read(memory, at, 8))
        .ok_or("raid air region roster unreadable")?;
    walk.regions = roster.count as usize;
    held.grow(walk.regions, held.next_countries.len(), held.rows.len())
        .map_err(|_| "capture buffer allocation failed")?;
    read_regions(memory, base, roster, &mut held.next_regions[..walk.regions])?;
    let regions = &held.next_regions[..walk.regions];
    let last = regions
        .iter()
        .rposition(|region| region.present)
        .ok_or("raid air region roster empty")?;
    let mut slot_len = 0;
    for (slot, region) in regions.iter().enumerate() {
        if region.updated(slot, phase) {
            held.slots[slot_len] = slot as u32;
            slot_len += 1;
        }
    }
    let slots = &held.slots[..slot_len];
    let carried = held.hour == Some(hour.wrapping_sub(1))
        && held.period == period
        && held.regions[..held.region_len] == *regions;
    walk.full = !carried;
    let previous = &held.countries[..if carried { held.country_len } else { 0 }];
    let previous_rows = &held.rows[..held.row_len];
    let next = &mut held.next_countries;
    let zero = &*held.zero.get_or_insert_with(|| Arc::new(Menu::default()));
    let scratch = &mut held.menu_scratch;
    let (mut len, mut country, mut row) = (0, 0, 0);
    let mut countries = 0usize;
    cstrategic_air::visit(memory, base, game, |root| {
        let scores = root
            .address
            .checked_add(SCORES)
            .and_then(|at| Array::read(memory, at, STRIDE))
            .ok_or("raid air score array unreadable")?;
        if scores.count as usize != regions.len() {
            return Err("raid air score count differs from region roster");
        }
        while previous
            .get(country)
            .is_some_and(|held| held.canonical_slot < root.canonical_slot)
        {
            row += previous[country].rows;
            country += 1;
        }
        let first = len;
        let target = Target {
            country: root.country,
            last,
            regions,
            zero,
        };
        match previous.get(country).filter(|kept| {
            kept.canonical_slot == root.canonical_slot
                && kept.id == root.country
                && kept.address == root.address
                && kept.data == scores.data
        }) {
            Some(kept) => carry(
                memory,
                scores,
                &target,
                slots,
                previous_rows
                    .get(row..row + kept.rows)
                    .ok_or("held raid air scores inconsistent")?,
                phase,
                scratch,
                output,
                &mut len,
            )?,
            None => read_all(memory, scores, &target, scratch, output, &mut len)?,
        }
        let counted = countries
            .checked_add(1)
            .ok_or("raid air country count overflow")?;
        Buffer::Growing(&mut *next).ensure(counted)?;
        next[countries] = Country {
            canonical_slot: root.canonical_slot,
            id: root.country,
            address: root.address,
            data: scores.data,
            rows: len - first,
        };
        countries = counted;
        Ok(())
    })?;
    walk.countries = countries;
    Ok((len, period))
}

const REGION_FIELDS: [RecordField; 4] = [
    field(0, 0, 8),
    field(cstrategic_region::PROVINCES_COUNT, 8, 4),
    field(
        cstrategic_region::ID,
        12,
        cstrategic_region::RUNTIME_SLOT + 4 - cstrategic_region::ID,
    ),
    field(cstrategic_region::AIR_PHASE, 24, 4),
];
const REGION_LAYOUT: PosternLayout = PosternLayout::new(
    &REGION_FIELDS,
    &postern_fields(REGION_FIELDS, cstrategic_region::POSTERN_INSERT),
    28,
);

const fn field(source_offset: usize, destination_offset: usize, len: usize) -> RecordField {
    RecordField {
        source_offset,
        destination_offset,
        len,
    }
}

fn read_region_serial(memory: &impl Memory, pointer: usize, out: &mut [u8; 28]) -> bool {
    let (vtable, rest) = out.split_at_mut(8);
    let (provinces, rest) = rest.split_at_mut(4);
    let (identity, phase) = rest.split_at_mut(12);
    let (Some(p_provinces), Some(p_identity), Some(p_phase)) = (
        pointer.checked_add(cstrategic_region::PROVINCES_COUNT),
        pointer.checked_add(cstrategic_region::ID),
        pointer.checked_add(cstrategic_region::postern_offset(cstrategic_region::AIR_PHASE)),
    ) else {
        return false;
    };
    memory.copy_scattered(
        [pointer, p_provinces, p_identity, p_phase],
        &mut [vtable, provinces, identity, phase],
    ) == 4
}

fn read_regions(
    memory: &impl Memory,
    base: usize,
    roster: Array,
    regions: &mut [Region],
) -> Result<(), &'static str> {
    const BATCH: usize = 64;
    let expected = engine_sites::at(base, cstrategic_region::VTABLE_RVA)
        .ok_or("raid air region vtable address overflow")? as u64;
    let mut raw = [0_u8; BATCH * 8];
    let mut pointers = [0_usize; BATCH];
    let mut slots = [0_usize; BATCH];
    let mut bytes = [0_u8; BATCH * 28];
    for first in (0..regions.len()).step_by(BATCH) {
        let count = (regions.len() - first).min(BATCH);
        let source = roster
            .element(first as u32, 8)
            .ok_or("raid air region roster address overflow")?;
        if !memory.copy(source, &mut raw[..count * 8]) {
            return Err("raid air region pointers unreadable");
        }
        let mut live = 0;
        for (index, pointer) in raw[..count * 8].chunks_exact(8).enumerate() {
            let slot = first + index;
            regions[slot] = Region::default();
            let pointer = usize::try_from(u64::from_le_bytes(pointer.try_into().unwrap()))
                .map_err(|_| "raid air region pointer overflow")?;
            if pointer == 0 {
                if slot != 0 {
                    return Err("raid air region pointer null");
                }
                continue;
            }
            pointers[live] = pointer;
            slots[live] = slot;
            live += 1;
        }
        let copied = if live == 0 {
            0
        } else {
            memory.copy_records(
                RecordSources::Pointers(&pointers[..live]),
                REGION_LAYOUT.current(),
                &mut bytes[..live * 28],
            )
        };
        let done = (copied / REGION_FIELDS.len()).min(live);
        for index in done..live {
            let pointer = pointers[index];
            let offset = index * 28;
            if let Some(previous) = pointers[..index].iter().position(|&seen| seen == pointer) {
                let src = previous * 28;
                bytes.copy_within(src..src + 28, offset);
            } else {
                let record: &mut [u8; 28] = (&mut bytes[offset..offset + 28]).try_into().unwrap();
                if !read_region_serial(memory, pointer, record) {
                    return Err("raid air region unreadable");
                }
            }
        }
        for (record, &slot) in bytes[..live * 28].chunks_exact(28).zip(&slots[..live]) {
            let word = |at: usize| u32::from_le_bytes(record[at..at + 4].try_into().unwrap());
            if u64::from_le_bytes(record[..8].try_into().unwrap()) != expected {
                return Err("raid air region vtable mismatch");
            }
            if word(20) as usize != slot {
                return Err("raid air region runtime slot differs from roster");
            }
            regions[slot] = Region {
                id: word(12),
                phase: word(24) as i32,
                present: true,
                provinces: word(8) != 0,
            };
        }
    }
    Ok(())
}

struct Target<'a> {
    country: u32,
    last: usize,
    regions: &'a [Region],
    zero: &'a Arc<Menu>,
}

impl Target<'_> {
    #[expect(
        clippy::too_many_arguments,
        reason = "the slot, pair, spotting scale, read and held row are separate facts of one score, and the output and length are caller-owned"
    )]
    fn push(
        &self,
        slot: usize,
        pair: &[u8],
        air_spotting_scale: Option<i64>,
        read: menu::Read,
        held: Option<&Row>,
        output: &mut Vec<Row>,
        len: &mut usize,
    ) -> Result<(), &'static str> {
        let changed;
        let (menu, menu_bytes) = match read {
            menu::Read::Unavailable => (None, 0),
            menu::Read::Zero => (Some(self.zero), 0),
            menu::Read::Same => match held {
                Some(held) => (held.menu.as_ref(), held.menu_bytes),
                None => return Err("raid air menu held row missing"),
            },
            menu::Read::Changed(menu) => {
                changed = menu;
                (
                    Some(&changed),
                    u32::try_from(changed.allocated_bytes()).unwrap_or(u32::MAX),
                )
            }
        };
        let friendly = i64::from_le_bytes(pair[..8].try_into().unwrap());
        let enemy = i64::from_le_bytes(pair[8..16].try_into().unwrap());
        let impact = i64::from_le_bytes(pair[IMPACT..IMPACT + 8].try_into().unwrap());
        let friendly_missions = u16::from_le_bytes(
            pair[FRIENDLY_MISSIONS..FRIENDLY_MISSIONS + 2]
                .try_into()
                .unwrap(),
        );
        let enemy_missions = u16::from_le_bytes(pair[ENEMY_MISSIONS..ENTRY].try_into().unwrap());
        if friendly == 0
            && enemy == 0
            && friendly_missions == 0
            && enemy_missions == 0
            && air_spotting_scale == Some(0)
            && menu.is_some_and(|menu| Arc::ptr_eq(menu, self.zero) || menu.is_zero())
            && slot != self.last
        {
            return Ok(());
        }
        push(
            output,
            len,
            &Row {
                country: self.country,
                region: self.regions[slot].id,
                slot: slot as u32,
                friendly,
                enemy,
                impact,
                friendly_missions,
                enemy_missions,
                air_spotting_scale,
                menu: None,
                menu_bytes: 0,
            },
            menu,
            menu_bytes,
        )
    }
}

fn push(
    output: &mut Vec<Row>,
    len: &mut usize,
    row: &Row,
    menu: Option<&Arc<Menu>>,
    menu_bytes: u32,
) -> Result<(), &'static str> {
    let next = len.checked_add(1).ok_or("raid air score count overflow")?;
    Buffer::Growing(&mut *output).ensure(next)?;
    output[*len].assign(row, menu, menu_bytes);
    *len = next;
    Ok(())
}

fn carry_row(output: &mut Vec<Row>, len: &mut usize, row: &Row) -> Result<(), &'static str> {
    push(output, len, row, row.menu.as_ref(), row.menu_bytes)
}

const MENU_REDUCTIONS: usize = 0x30;
const FULL_ENTRY: usize = AIR_SPOTTING_SCALE + 8;
const FULL_CONTIGUOUS: [RecordField; 1] = [field(0, 0, FULL_ENTRY)];
const FULL_CONTIGUOUS_LAYOUT: RecordLayout<'static> =
    RecordLayout::new(&FULL_CONTIGUOUS, FULL_ENTRY).expect("valid contiguous raid air score layout");
const FULL: [RecordField; 3] = [
    field(0, 0, ENTRY),
    field(MENU_REDUCTIONS, MENU_REDUCTIONS, 64),
    field(AIR_SPOTTING_SCALE, AIR_SPOTTING_SCALE, 8),
];
const FULL_LAYOUT: RecordLayout<'static> =
    RecordLayout::new(&FULL, FULL_ENTRY).expect("valid full raid air score layout");
const BATCH: usize = 128;

#[inline]
fn is_fast_zero(entry: &[u8]) -> bool {
    let u64_at = |o: usize| u64::from_le_bytes(entry[o..o + 8].try_into().unwrap());
    let missions = u32::from_le_bytes(
        entry[FRIENDLY_MISSIONS..FRIENDLY_MISSIONS + 4]
            .try_into()
            .unwrap(),
    );
    (u64_at(0)
        | u64_at(8)
        | u64_at(0x10)
        | u64_at(0x30)
        | u64_at(0x38)
        | u64_at(0x40)
        | u64_at(0x48)
        | u64_at(0x58)
        | u64_at(0x68)
        | u64_at(AIR_SPOTTING_SCALE)
        | u64::from(missions))
        == 0
        && usize::try_from(u64_at(0x50)).is_ok_and(|head| head != 0)
        && usize::try_from(u64_at(0x60)).is_ok_and(|head| head != 0)
}

fn read_entries<'a>(
    memory: &impl Memory,
    count: usize,
    mut sources: impl FnMut(usize, usize) -> Result<RecordSources<'a>, &'static str>,
    mut address_at: impl FnMut(usize) -> Result<usize, &'static str>,
    full: &mut [u8; BATCH * FULL_ENTRY],
    scales: &mut [Option<i64>; BATCH],
    menu_ok: &mut [bool; BATCH],
) -> Result<bool, &'static str> {
    let mut all_menus = true;
    let mut at = 0;
    while at < count {
        let fast = memory.copy_records(
            sources(at, count - at)?,
            &FULL_CONTIGUOUS_LAYOUT,
            &mut full[at * FULL_ENTRY..count * FULL_ENTRY],
        );
        for index in at..at + fast {
            let entry = &full[index * FULL_ENTRY..(index + 1) * FULL_ENTRY];
            scales[index] = Some(i64::from_le_bytes(
                entry[AIR_SPOTTING_SCALE..FULL_ENTRY].try_into().unwrap(),
            ));
            menu_ok[index] = true;
        }
        at += fast;
        if at == count {
            break;
        }
        let copied = memory.copy_records(
            sources(at, 1)?,
            &FULL_LAYOUT,
            &mut full[at * FULL_ENTRY..(at + 1) * FULL_ENTRY],
        );
        match copied {
            0 => return Err("raid air score pair unreadable"),
            1 => {
                menu_ok[at] = false;
                all_menus = false;
                scales[at] = address_at(at)?
                    .checked_add(AIR_SPOTTING_SCALE)
                    .and_then(|addr| read::<i64>(memory, addr));
            }
            2 => {
                menu_ok[at] = true;
                scales[at] = None;
            }
            _ => {
                let entry = &full[at * FULL_ENTRY..(at + 1) * FULL_ENTRY];
                scales[at] = Some(i64::from_le_bytes(
                    entry[AIR_SPOTTING_SCALE..FULL_ENTRY].try_into().unwrap(),
                ));
                menu_ok[at] = true;
            }
        }
        at += 1;
    }
    Ok(all_menus)
}

fn read_all(
    memory: &impl Memory,
    scores: Array,
    target: &Target<'_>,
    scratch: &mut menu::Scratch,
    output: &mut Vec<Row>,
    len: &mut usize,
) -> Result<(), &'static str> {
    let mut reads = scratch.take_reads();
    let result = (|| -> Result<(), &'static str> {
        for first in (0..scores.count as usize).step_by(BATCH) {
            let count = (scores.count as usize - first).min(BATCH);
            let buffers = scratch.buffers();
            let all_menus = read_entries(
                memory,
                count,
                |at, span| {
                    let base = scores
                        .element((first + at) as u32, STRIDE)
                        .ok_or("raid air score address overflow")?;
                    Ok(RecordSources::Strided {
                        base,
                        stride: STRIDE,
                        count: span,
                    })
                },
                |at| {
                    scores
                        .element((first + at) as u32, STRIDE)
                        .ok_or("raid air scale address overflow")
                },
                &mut buffers.full,
                &mut buffers.scales,
                &mut buffers.menu_ok,
            )?;
            let mut active_len = 0;
            for index in 0..count {
                let slot = first + index;
                if !target.regions[slot].present {
                    continue;
                }
                let entry = &buffers.full[index * FULL_ENTRY..(index + 1) * FULL_ENTRY];
                if (all_menus || buffers.menu_ok[index])
                    && buffers.scales[index] == Some(0)
                    && is_fast_zero(entry)
                {
                    continue;
                }
                buffers.active[active_len] = index;
                active_len += 1;
            }
            menu::read_selected_entries(
                memory,
                FULL_ENTRY,
                active_len,
                all_menus,
                &[],
                scratch,
                &mut reads,
            );
            let buffers = scratch.buffers();
            let mut cursor = 0;
            for index in 0..count {
                let slot = first + index;
                if !target.regions[slot].present {
                    continue;
                }
                let entry = &buffers.full[index * FULL_ENTRY..(index + 1) * FULL_ENTRY];
                if cursor < active_len && buffers.active[cursor] == index {
                    let read = std::mem::replace(&mut reads[cursor], menu::Read::Unavailable);
                    cursor += 1;
                    target.push(
                        slot,
                        &entry[..ENTRY],
                        buffers.scales[index],
                        read,
                        None,
                        output,
                        len,
                    )?;
                } else if slot == target.last {
                    target.push(
                        slot,
                        &entry[..ENTRY],
                        buffers.scales[index],
                        menu::Read::Zero,
                        None,
                        output,
                        len,
                    )?;
                }
            }
        }
        Ok(())
    })();
    scratch.return_reads(reads);
    result
}

#[expect(
    clippy::too_many_arguments,
    reason = "the scores, target, slots, held rows and phase come from the caller, and the scratch, output and length are caller-owned"
)]
fn carry(
    memory: &impl Memory,
    scores: Array,
    target: &Target<'_>,
    slots: &[u32],
    held: &[Row],
    phase: i32,
    scratch: &mut menu::Scratch,
    output: &mut Vec<Row>,
    len: &mut usize,
) -> Result<(), &'static str> {
    let updated = |row: &Row| target.regions[row.slot as usize].updated(row.slot as usize, phase);
    let mut next = 0;
    let mut reads = scratch.take_reads();
    let result = (|| -> Result<(), &'static str> {
        for batch in slots.chunks(BATCH) {
            let count = batch.len();
            let buffers = scratch.buffers();
            for (address, slot) in buffers.addresses[..count].iter_mut().zip(batch) {
                *address = scores
                    .element(*slot, STRIDE)
                    .ok_or("raid air score address overflow")?;
            }
            let slice = &buffers.addresses[..count];
            let all_menus = read_entries(
                memory,
                count,
                |at, span| Ok(RecordSources::Pointers(&slice[at..at + span])),
                |at| Ok(slice[at]),
                &mut buffers.full,
                &mut buffers.scales,
                &mut buffers.menu_ok,
            )?;
            let mut active_len = 0;
            let mut active_prev: [Option<&Row>; BATCH] = [None; BATCH];
            let mut active_menus: [Option<&Arc<Menu>>; BATCH] = [None; BATCH];
            let mut ahead = next;
            for (index, &slot) in batch.iter().enumerate() {
                let entry = &buffers.full[index * FULL_ENTRY..(index + 1) * FULL_ENTRY];
                if (all_menus || buffers.menu_ok[index])
                    && buffers.scales[index] == Some(0)
                    && is_fast_zero(entry)
                {
                    continue;
                }
                while held.get(ahead).is_some_and(|row| row.slot < slot) {
                    ahead += 1;
                }
                let prev = held.get(ahead).filter(|row| row.slot == slot);
                buffers.active[active_len] = index;
                active_prev[active_len] = prev;
                active_menus[active_len] = prev.and_then(|row| row.menu.as_ref());
                active_len += 1;
            }
            menu::read_selected_entries(
                memory,
                FULL_ENTRY,
                active_len,
                all_menus,
                &active_menus[..active_len],
                scratch,
                &mut reads,
            );
            let buffers = scratch.buffers();
            let mut cursor = 0;
            for (index, &slot) in batch.iter().enumerate() {
                while let Some(row) = held.get(next).filter(|row| row.slot <= slot) {
                    next += 1;
                    if row.slot < slot && !updated(row) {
                        carry_row(output, len, row)?;
                    }
                }
                let entry = &buffers.full[index * FULL_ENTRY..(index + 1) * FULL_ENTRY];
                if cursor < active_len && buffers.active[cursor] == index {
                    let read = std::mem::replace(&mut reads[cursor], menu::Read::Unavailable);
                    let prev = active_prev[cursor];
                    cursor += 1;
                    target.push(
                        slot as usize,
                        &entry[..ENTRY],
                        buffers.scales[index],
                        read,
                        prev,
                        output,
                        len,
                    )?;
                } else if slot as usize == target.last {
                    target.push(
                        slot as usize,
                        &entry[..ENTRY],
                        buffers.scales[index],
                        menu::Read::Zero,
                        None,
                        output,
                        len,
                    )?;
                }
            }
        }
        for row in &held[next..] {
            if !updated(row) {
                carry_row(output, len, row)?;
            }
        }
        Ok(())
    })();
    scratch.return_reads(reads);
    result
}
