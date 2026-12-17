
use engine_native_memory::{
    Memory,
    cpdx_array::{self, Array},
    msvc_string,
    read,
    walk::Outcome,
};
use engine_native::cfaction::{self, system as cfaction_system};
use engine_sites::Rva;

pub const VTABLE_RVA: Rva = Rva(0x02a9_8778);
pub const OWNER: usize = 0x08;
pub const THEATRES: usize = 0x10;
pub const THEATRE_STRIDE: usize = 0xa8;
pub const NAME: usize = 0x00;
pub const THEATRE_OWNER: usize = 0x20;
pub const COMMANDER: usize = 0x24;
pub const COUNTRIES: usize = 0x30;
pub const REGIONS: usize = 0x48;
pub const HIDDEN_FOR: usize = 0x88;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub faction: u64,
    pub ordinal: u32,
    pub icon_start: usize,
    pub icon_len: usize,
    pub name_start: usize,
    pub name_len: usize,
    pub owner: u32,
    pub commander: u64,
    pub countries_start: usize,
    pub countries_len: usize,
    pub regions_start: usize,
    pub regions_len: usize,
    pub country_count: u32,
    pub hidden_start: usize,
    pub hidden_len: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Walk {
    pub outcome: Outcome,
    pub icons_len: usize,
    pub names_len: usize,
    pub countries_len: usize,
    pub regions_len: usize,
    pub hidden_len: usize,
    pub required_rows: usize,
    pub required_icons: usize,
    pub required_names: usize,
    pub required_countries: usize,
    pub required_regions: usize,
    pub required_hidden: usize,
}

impl Walk {
    fn empty(outcome: Outcome) -> Self {
        Self {
            outcome,
            icons_len: 0,
            names_len: 0,
            countries_len: 0,
            regions_len: 0,
            hidden_len: 0,
            required_rows: 0,
            required_icons: 0,
            required_names: 0,
            required_countries: 0,
            required_regions: 0,
            required_hidden: 0,
        }
    }
}

pub struct Arenas<'a> {
    pub rows: engine_native_memory::walk::Buffer<'a, Row>,
    pub icons: engine_native_memory::walk::Buffer<'a, u8>,
    pub names: engine_native_memory::walk::Buffer<'a, u8>,
    pub countries: engine_native_memory::walk::Buffer<'a, u32>,
    pub regions: engine_native_memory::walk::Buffer<'a, u32>,
    pub hidden: engine_native_memory::walk::Buffer<'a, u32>,
}

pub struct Storage<'a> {
    pub rows: &'a mut Vec<Row>,
    pub icons: &'a mut Vec<u8>,
    pub names: &'a mut Vec<u8>,
    pub countries: &'a mut Vec<u32>,
    pub regions: &'a mut Vec<u32>,
    pub hidden: &'a mut Vec<u32>,
}

pub fn count(memory: &impl Memory, base: usize, game_state: usize) -> Walk {
    use engine_native_memory::walk::Buffer::Count;
    walk_buffer(
        memory,
        base,
        game_state,
        Arenas {
            rows: Count,
            icons: Count,
            names: Count,
            countries: Count,
            regions: Count,
            hidden: Count,
        },
    )
}

pub fn walk(memory: &impl Memory, base: usize, game_state: usize, storage: Storage<'_>) -> Walk {
    use engine_native_memory::walk::Buffer::Growing;
    walk_buffer(
        memory,
        base,
        game_state,
        Arenas {
            rows: Growing(storage.rows),
            icons: Growing(storage.icons),
            names: Growing(storage.names),
            countries: Growing(storage.countries),
            regions: Growing(storage.regions),
            hidden: Growing(storage.hidden),
        },
    )
}

pub fn walk_buffer(memory: &impl Memory, base: usize, game_state: usize, arenas: Arenas<'_>) -> Walk {
    let Arenas {
        rows: mut output,
        mut icons,
        mut names,
        mut countries,
        mut regions,
        mut hidden,
    } = arenas;
    let mut walk = Walk::empty(Outcome::Rows { len: 0 });
    let result = (|| {
        let roster = cfaction_system::roster(memory, base, game_state)?;
        let mut len = 0_usize;
        let mut unread_rows = 0_u32;
        for index in 0..roster.count {
            let (faction, id) = cfaction_system::faction(memory, base, roster, index)?;
            let theatres = manager(memory, base, faction)?;
            if theatres.count == 0 {
                continue;
            }
            let icon = faction
                .checked_add(cfaction::ICON)
                .ok_or("faction address overflow")
                .and_then(|at| msvc_string::Descriptor::read(memory, at))
                .map_err(|_| "faction icon string unreadable or invalid")?;
            walk.required_icons = walk
                .required_icons
                .checked_add(icon.len)
                .ok_or("faction icon byte count overflow")?;
            let mut icon_span = None;
            for ordinal in 0..theatres.count {
                let at = theatres
                    .element(ordinal, THEATRE_STRIDE)
                    .ok_or("faction theatre unreadable")?;
                let entry =
                    read::<[u8; THEATRE_STRIDE]>(memory, at).ok_or("faction theatre unreadable")?;
                let array = |offset: usize| {
                    let header = entry[offset..offset + 16].try_into().expect("16 bytes");
                    Array::from_header(header, 4).ok_or("faction theatre array header invalid")
                };
                let word = |offset: usize| {
                    u32::from_le_bytes(entry[offset..offset + 4].try_into().expect("4 bytes"))
                };
                let name = msvc_string::Descriptor::from_header(
                    memory,
                    at.checked_add(NAME).ok_or("faction theatre address overflow")?,
                    entry[NAME..NAME + msvc_string::STRIDE]
                        .try_into()
                        .expect("string header"),
                )
                .map_err(|_| "faction theatre name unreadable or invalid")?;
                let owner = word(THEATRE_OWNER);
                let commander = u64::from(word(COMMANDER)) | u64::from(word(COMMANDER + 4)) << 32;
                let member_tags = array(COUNTRIES)?;
                let region_ids = array(REGIONS)?;
                let hidden_tags = array(HIDDEN_FOR)?;
                let (name_len, country_count, region_count, hidden_count) = (
                    name.len,
                    member_tags.count as usize,
                    region_ids.count as usize,
                    hidden_tags.count as usize,
                );
                walk.required_rows += 1;
                walk.required_names = walk
                    .required_names
                    .checked_add(name_len)
                    .ok_or("faction theatre name byte count overflow")?;
                walk.required_countries += country_count;
                walk.required_regions += region_count;
                walk.required_hidden += hidden_count;
                output.ensure(
                    len.checked_add(1)
                        .ok_or("faction theatre row count overflow")?,
                )?;
                names.ensure(
                    walk.names_len
                        .checked_add(name_len)
                        .ok_or("faction theatre name byte count overflow")?,
                )?;
                countries.ensure(
                    walk.countries_len
                        .checked_add(country_count)
                        .ok_or("faction theatre country count overflow")?,
                )?;
                regions.ensure(
                    walk.regions_len
                        .checked_add(region_count)
                        .ok_or("faction theatre region count overflow")?,
                )?;
                hidden.ensure(
                    walk.hidden_len
                        .checked_add(hidden_count)
                        .ok_or("faction theatre hidden count overflow")?,
                )?;
                if icon_span.is_none() {
                    icons.ensure(
                        walk.icons_len
                            .checked_add(icon.len)
                            .ok_or("faction icon byte count overflow")?,
                    )?;
                }
                let fits = len < output.len()
                    && name_len <= names.len() - walk.names_len
                    && country_count <= countries.len() - walk.countries_len
                    && region_count <= regions.len() - walk.regions_len
                    && hidden_count <= hidden.len() - walk.hidden_len
                    && (icon_span.is_some() || icon.len <= icons.len() - walk.icons_len);
                if !fits {
                    unread_rows = unread_rows
                        .checked_add(1)
                        .ok_or("faction theatre unread count overflow")?;
                    continue;
                }
                let (icon_start, icon_len) = match icon_span {
                    Some(span) => span,
                    None => {
                        let start = walk.icons_len;
                        icon.copy(memory, &mut icons[start..])
                            .map_err(|_| "faction icon bytes unreadable")?;
                        walk.icons_len += icon.len;
                        *icon_span.insert((start, icon.len))
                    }
                };
                let name_start = walk.names_len;
                name.copy(memory, &mut names[name_start..name_start + name_len])
                    .map_err(|_| "faction theatre name bytes unreadable")?;
                walk.names_len += name_len;
                let countries_start = walk.countries_len;
                cpdx_array::copy_u32s(
                    memory,
                    member_tags,
                    &mut countries[countries_start..countries_start + country_count],
                    "faction theatre countries unreadable",
                )?;
                walk.countries_len += country_count;
                let regions_start = walk.regions_len;
                cpdx_array::copy_u32s(
                    memory,
                    region_ids,
                    &mut regions[regions_start..regions_start + region_count],
                    "faction theatre regions unreadable",
                )?;
                walk.regions_len += region_count;
                let hidden_start = walk.hidden_len;
                cpdx_array::copy_u32s(
                    memory,
                    hidden_tags,
                    &mut hidden[hidden_start..hidden_start + hidden_count],
                    "faction theatre hidden tags unreadable",
                )?;
                walk.hidden_len += hidden_count;
                output[len] = Row {
                    faction: id,
                    ordinal,
                    icon_start,
                    icon_len,
                    name_start,
                    name_len,
                    owner,
                    commander,
                    countries_start,
                    countries_len: country_count,
                    regions_start,
                    regions_len: region_count,
                    country_count: member_tags.count,
                    hidden_start,
                    hidden_len: hidden_count,
                };
                len += 1;
            }
        }
        Ok(if unread_rows == 0 {
            Outcome::Rows { len }
        } else {
            Outcome::Truncated { len, unread_rows }
        })
    })();
    match result {
        Ok(outcome) => Walk { outcome, ..walk },
        Err(reason) => Walk::empty(Outcome::Unavailable { reason }),
    }
}

fn manager(memory: &impl Memory, base: usize, faction: usize) -> Result<Array, &'static str> {
    let manager = faction
        .checked_add(cfaction::THEATER_MANAGER)
        .ok_or("faction address overflow")?;
    let header = read::<[u8; 0x20]>(memory, manager).ok_or("faction theatre manager unreadable")?;
    let word = |at: usize| u64::from_le_bytes(header[at..at + 8].try_into().expect("8 bytes"));
    let expected = engine_sites::at(base, VTABLE_RVA).ok_or("module address overflow")?;
    if word(0) != expected as u64 {
        return Err("faction theatre manager vtable mismatch");
    }
    if word(OWNER) != faction as u64 {
        return Err("faction theatre manager owner differs from faction");
    }
    Array::from_header(
        header[THEATRES..THEATRES + 16]
            .try_into()
            .expect("16 bytes"),
        THEATRE_STRIDE,
    )
    .ok_or("faction theatre array header invalid")
}
