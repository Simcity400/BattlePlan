use super::super::{complete, cores::words};
use super::{
    ActiveSlot, Array, Block, COUNTRY_STATUS, Country, Game, MAX_LEVEL, ResearchStatus, Result,
    STATUS, TECHNOLOGY, modifiers::Rows, status, tech,
};
use engine_native::cfaction;
use engine_native_memory::walk::Buffer;
use engine_research::ctechnology_sharing_group as group;
use engine_sites::Rva;
use replay_data::rows::{
    ResearchModifierRow as Row, TableRows, TechSharingGroupRow, TechSharingMemberRow,
};
use std::collections::HashMap;

const GROUP: Rva = Rva(0x44a0630);
const FACTION_GROUP: Rva = Rva(0x436cdb8);
const GROUP_TEMPLATE: Rva = Rva(0x43bbd68);
const FACTION: Rva = Rva(0x43693c8);
pub(super) const ROSTER: usize = 0x118;
const COUNTRY_FACTION: usize = 0x2c8;
const DOCTRINE: usize = 0x3f9;
const CATEGORIES: usize = 0x2b0;
const PREDECESSORS: usize = 0xc8;
const CATEGORY_SIZE: usize = 40;

pub(super) struct Roster {
    links: Vec<u32>,
    countries: HashMap<u32, Country>,
}

impl Roster {
    pub(super) fn read(game: &Game, countries: &[Country], links: Array) -> Result<Self> {
        Ok(Self {
            links: words(game, links)?,
            countries: countries
                .iter()
                .map(|&country| (country.canonical_slot, country))
                .collect(),
        })
    }

    fn resolve(&self, raw: u32) -> Result<Country> {
        self.links
            .get(raw as usize)
            .and_then(|slot| self.countries.get(slot))
            .copied()
            .ok_or("native research sharing member missing from roster")
    }
}

pub(super) fn tables(game: &Game, state: usize, roster: Result<&Roster>) -> Result<[TableRows; 2]> {
    let mut groups = Vec::new();
    let mut members = Vec::new();
    let walk = group::walk_buffer_with(
        game,
        state,
        Buffer::Growing(&mut groups),
        Buffer::Growing(&mut members),
        || {
            let roster = roster?;
            Ok((game.site(GROUP)?, move |country| roster.resolve(country)))
        },
    );
    let groups = complete(walk.groups, groups)?
        .into_iter()
        .map(|row| TechSharingGroupRow {
            id: row.id,
            base_bonus: row.base_bonus,
            member_count: row.member_count,
        })
        .collect();
    let members = complete(walk.members, members)?
        .into_iter()
        .map(|row| TechSharingMemberRow {
            group: row.group,
            ordinal: row.ordinal,
            country: row.country,
            bonus: row.bonus,
        })
        .collect();
    Ok([
        TableRows::TechSharingGroups(groups),
        TableRows::TechSharingMembers(members),
    ])
}

pub(super) struct Group {
    id: u32,
    base: i64,
    bonus: i64,
    members: Vec<u32>,
    filters: Option<Array>,
    name: Vec<u8>,
}

pub(super) fn read(
    game: &Game,
    status: &ResearchStatus,
    roster: &Roster,
    active: bool,
    rows: &mut Rows,
) -> Result<Vec<Group>> {
    let pointers = status.sharing_groups.as_ref().map_err(|&reason| reason)?;
    if game.sharing_roster {
        rows.push(
            Row::SHARING_ROSTER,
            -1,
            0,
            pointers.len() as u32,
            0,
            Vec::new(),
        )?;
    }
    let mut groups = Vec::new();
    for &pointer in pointers {
        let vtable = game.pointer(pointer, 0)?;
        let has_template = vtable == game.site(GROUP)?;
        if !has_template && vtable != game.site(FACTION_GROUP)? {
            return Err("native research sharing group type mismatch");
        }
        let id = game.field::<u32>(pointer, group::ID_TOKEN)?;
        if game.sharing_roster {
            rows.value(Row::SHARING_ROSTER, i64::from(id))?;
        }
        if !active {
            continue;
        }
        let mut group = Group {
            id,
            base: game.field(pointer, group::BASE_BONUS)?,
            bonus: 0,
            members: words(
                game,
                game.array(pointer, group::MEMBERS, group::MEMBER_STRIDE)?,
            )?,
            filters: None,
            name: Vec::new(),
        };
        let bonuses = game.array(pointer, group::BONUSES, group::BONUS_STRIDE)?;
        if group.members.len() != bonuses.count as usize {
            return Err("native research sharing member and bonus counts differ");
        }
        for (index, &member) in group.members.iter().enumerate() {
            if roster.resolve(member)?.canonical_slot == status.country.canonical_slot {
                let address = bonuses
                    .element(index as u32, group::BONUS_STRIDE)
                    .ok_or("native research sharing bonus missing")?;
                group.bonus = game.field(address, 0)?;
                break;
            }
        }
        if has_template {
            let template = game.pointer(pointer, group::TEMPLATE)?;
            game.check(
                template,
                GROUP_TEMPLATE,
                "native research sharing template type mismatch",
            )?;
            group.name = game.text(template + 0x10)?;
            group.filters = Some(game.array(template, 0x80, CATEGORY_SIZE)?);
            if game.field::<u8>(template, 0x78)? != 0 {
                let diplomacy = game.diplomacy(status.country.pointer)?;
                let faction = game.pointer(diplomacy, COUNTRY_FACTION)?;
                group.members.clear();
                if faction != 0 {
                    game.reference(faction, FACTION, cfaction::REFERENCE_TYPE)?;
                    for member in game.pointers(faction, cfaction::MEMBERS)? {
                        group.members.push(game.field(member, 8)?);
                    }
                }
            }
        }
        groups.push(group);
    }
    Ok(groups)
}

fn categories(game: &Game, entries: Array, kind: u8, owner: u32, rows: &mut Rows) -> Result<()> {
    for index in 0..entries.count {
        let pointer = entries
            .element(index, CATEGORY_SIZE)
            .ok_or("invalid native research category")?;
        let body = Block::<CATEGORY_SIZE>::read(game, pointer)?;
        rows.push(
            kind,
            0,
            0,
            owner,
            body.field(32)?,
            body.text(game, pointer, 0)?,
        )?;
    }
    Ok(())
}

pub(super) fn capture(
    game: &Game,
    groups: &[Group],
    roster: &Roster,
    slot: &ActiveSlot,
    rows: &mut Rows,
) -> Result<()> {
    if groups.is_empty() {
        return Ok(());
    }
    let doctrine = game.field::<u8>(slot.template, DOCTRINE)?;
    rows.value(Row::SHARING_DOCTRINE, i64::from(doctrine))?;
    if doctrine != 0 {
        return Ok(());
    }
    let list = game.array(slot.template, CATEGORIES, CATEGORY_SIZE)?;
    categories(game, list, Row::SHARING_CATEGORY, u32::MAX, rows)?;
    let max_level = game.field::<i32>(slot.template, MAX_LEVEL)?;
    for group in groups {
        let ordinal = rows.push(
            Row::SHARING,
            group.base,
            group.bonus,
            group.members.len() as u32,
            group.id,
            group.name.clone(),
        )?;
        if let Some(filters) = group.filters {
            categories(game, filters, Row::SHARING_FILTER, ordinal, rows)?;
        }
        for &raw in &group.members {
            let country = roster.resolve(raw)?;
            let member = technology(game, country, slot)?;
            let (kind, level) = match member {
                Some((_, level)) => (Row::SHARING_MEMBER, level),
                None => (Row::SHARING_MISSING_MEMBER, 0),
            };
            let owner = rows.push(
                kind,
                i64::from(level),
                i64::from(max_level),
                ordinal,
                raw,
                Vec::new(),
            )?;
            if let Some((technology, _)) = member {
                for predecessor in game.pointers(technology, PREDECESSORS)? {
                    let classifier = game.field::<u32>(predecessor, tech::CLASSIFIER)?;
                    rows.push(
                        Row::SHARING_PREDECESSOR,
                        i64::from(classifier),
                        0,
                        owner,
                        0,
                        Vec::new(),
                    )?;
                }
            }
        }
    }
    Ok(())
}

fn technology(game: &Game, country: Country, slot: &ActiveSlot) -> Result<Option<(usize, i32)>> {
    let status = game.pointer(country.pointer, COUNTRY_STATUS)?;
    game.check(
        status,
        STATUS,
        "native sharing member technology status type mismatch",
    )?;
    if game.pointer(status, status::COUNTRY)? != country.pointer {
        return Err("native sharing member technology owner mismatch");
    }
    let list = game.array(status, status::TECHNOLOGIES_DATA, 8)?;
    let index = (slot.database_index - 1) as u32;
    if index >= list.count {
        return Ok(None);
    }
    let address = list
        .element(index, 8)
        .ok_or("invalid native research sharing member technology")?;
    let pointer = game.pointer(address, 0)?;
    if pointer == 0 {
        return Ok(None);
    }
    let body = Block::<{ tech::LEVEL + 4 }>::read(game, pointer)?;
    if body.pointer(0)? != game.site(TECHNOLOGY)?
        || body.pointer(tech::STATUS)? != status
        || body.pointer(tech::TEMPLATE)? != slot.template
        || body.field::<u32>(tech::DEFINITION_INDEX)? != slot.handle
    {
        return Err("native sharing member technology mismatch");
    }
    Ok(Some((pointer, body.field(tech::LEVEL)?)))
}
