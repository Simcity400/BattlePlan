use super::super::projects::{
    COUNTRY_STATUS, STATUS as PROGRAM_STATUS,
    scientists::{CHARACTER_SCIENTIST, MODIFIERS as SCIENTIST_MODIFIERS, SCIENTIST},
};
use super::super::{
    COUNTRY_PRODUCTION,
    appearance::CHARACTER,
    cores::words,
    equipment::EQUIPMENT_VARIANT,
    modifiers::{COUNTRY_MODIFIERS, Modifiers},
};
use super::{ActiveSlot, Block, Game, ResearchStatus, Result, YEAR, grants, sharing};
use engine_executable::modifier_keys as keys;
use engine_native::{ccharacter, modifier_accumulator::lookup_at, modifier_definition::Operands};
use engine_native_memory::modifier_cache::Value;
use engine_sites::Rva;
use replay_data::rows::ResearchModifierRow as Row;

const MINIMUM_SPEED: (Rva, Rva) = (Rva(0x45a89a0), Rva(0x44458f8));
const AHEAD_FACTOR: (Rva, Rva) = (Rva(0x45a8930), Rva(0x4445770));
const SHARING_MAXIMUM: (Rva, Rva) = (Rva(0x45a8950), Rva(0x44457e0));
const LICENSE: (Rva, Rva) = (Rva(0x45a8960), Rva(0x4445818));
const IDEA: Rva = Rva(0x43ac768);
const IDEA_TOKEN: usize = 0x18;
const CHARACTER_TOKEN: usize = 0x40;
const SCIENTIST_MAP: usize = 0xa0;
const CATEGORY_SPEED: usize = 0x190;
const DESIGN_SPEED: usize = 0x1a0;
const DESIGN_REFERENCE: usize = 0x20c;
const EXPERIENCE: usize = 0x208;
const EXPERIENCE_BONUS: usize = 0x520;
const IDEAS: usize = 0x110;
const SCRIPTS: usize = 0x128;
const SCIENTIST_CATEGORIES: usize = 0x140;
const EQUIPMENT: usize = 0x68;
const PRODUCTION_LICENSES: usize = 0x1b0;
const VARIANT_DEFINITION: usize = 0x3f8;

pub(super) struct Rows {
    current: Row,
    output: Vec<Row>,
}

impl Rows {
    pub(super) fn start(&mut self, index: u32, handle: u32) {
        self.current.index = index;
        self.current.technology_handle = handle;
        self.current.ordinal = 0;
    }

    pub(super) fn push(
        &mut self,
        kind: u8,
        raw: i64,
        auxiliary: i64,
        count: u32,
        source_id: u32,
        name: Vec<u8>,
    ) -> Result<u32> {
        let ordinal = self.current.ordinal;
        self.output.push(Row {
            kind,
            raw,
            auxiliary,
            count,
            source_id,
            name,
            ..self.current
        });
        self.current.ordinal = ordinal
            .checked_add(1)
            .ok_or("native research modifier ordinal overflow")?;
        Ok(ordinal)
    }

    pub(super) fn value(&mut self, kind: u8, raw: i64) -> Result<()> {
        self.push(kind, raw, 0, 0, 0, Vec::new())?;
        Ok(())
    }

    fn modified(
        &mut self,
        kind: u8,
        value: Value,
        operands: Operands,
        count: u32,
        source_id: u32,
        name: Vec<u8>,
    ) -> Result<()> {
        let ordinal = self.push(kind, value.raw, 0, count, source_id, name)?;
        if value.present {
            self.push(
                Row::MODIFIER_METADATA,
                i64::from(operands.flags),
                i64::from(operands.eligibility_flags),
                operands.selector,
                ordinal,
                Vec::new(),
            )?;
        }
        Ok(())
    }
}

pub(super) fn capture(
    game: &Game,
    status: &ResearchStatus,
    active: &[ActiveSlot],
    grants: &[grants::Grant],
    roster: Result<&sharing::Roster>,
) -> Result<Vec<Row>> {
    let mut rows = Rows {
        current: Row {
            country: status.country.id,
            index: u32::MAX,
            ..Default::default()
        },
        output: Vec::new(),
    };
    if active.is_empty() {
        if game.sharing_roster {
            sharing::read(game, status, roster?, false, &mut rows)?;
        }
    } else {
        let roster = roster?;
        let modifiers = Modifiers::read(game)?;
        let root = status.country.pointer + COUNTRY_MODIFIERS;
        let key = keys::RESEARCH_SPEED_FACTOR;
        let speed = modifiers.operands(game, key, b"MODIFIER_RESEARCH_SPEED_FACTOR")?;
        rows.modified(
            Row::COUNTRY_SPEED,
            lookup_at(game, root, key)?,
            speed,
            0,
            0,
            Vec::new(),
        )?;
        rows.value(Row::AHEAD_FACTOR, game.research_define(AHEAD_FACTOR)?)?;
        rows.value(Row::MINIMUM_SPEED, game.research_define(MINIMUM_SPEED)?)?;
        rows.value(Row::SHARING_MAXIMUM, game.research_define(SHARING_MAXIMUM)?)?;
        let [tree] = game.raw_modifier_trees(root, [key])?;
        for node in tree
            .into_iter()
            .skip(1)
            .filter(|node| node.children == 0 && node.value != 0)
        {
            let value = Value {
                raw: node.value,
                present: true,
            };
            rows.modified(Row::COUNTRY_SOURCE, value, speed, 0, 0, node.name)?;
        }
        let groups = sharing::read(game, status, roster, true, &mut rows)?;
        if groups.is_empty() {
            rows.value(Row::SHARING_MULTIPLIER, 0)?;
        } else {
            let key = keys::RESEARCH_SHARING_PER_COUNTRY_BONUS_FACTOR;
            let operands = modifiers.operands(
                game,
                key,
                b"MODIFIER_RESEARCH_SHARING_PER_COUNTRY_BONUS_FACTOR",
            )?;
            rows.modified(
                Row::SHARING_MULTIPLIER,
                lookup_at(game, root, key)?,
                operands,
                0,
                0,
                Vec::new(),
            )?;
        }
        for slot in active {
            rows.start(slot.index, slot.handle);
            technology(game, slot, &mut rows)?;
            let license = licensed(game, status.country.pointer, slot.pointer)?;
            rows.value(
                Row::LICENSE,
                if license {
                    game.research_define(LICENSE)?
                } else {
                    0
                },
            )?;
            scientists(
                game,
                &modifiers,
                status.country.pointer,
                slot.pointer,
                &mut rows,
            )?;
            sharing::capture(game, &groups, roster, slot, &mut rows)?;
        }
    }
    grants::inventory(game, status.next_grant, grants, &mut rows)?;
    rows.output
        .sort_unstable_by_key(|row| (row.index, row.ordinal));
    Ok(rows.output)
}

fn technology(game: &Game, slot: &ActiveSlot, rows: &mut Rows) -> Result<()> {
    let technology = slot.pointer;
    rows.value(Row::TECHNOLOGY, i64::from(slot.handle))?;
    rows.value(
        Row::YEAR,
        i64::from(game.field::<i32>(slot.template, YEAR)?),
    )?;
    rows.value(Row::CATEGORY_SPEED, game.field(technology, CATEGORY_SPEED)?)?;
    let reference = game.field::<u64>(technology, DESIGN_REFERENCE)?;
    rows.push(
        Row::DESIGN_TEAM,
        game.field(technology, DESIGN_SPEED)?,
        reference as i64,
        reference as u32,
        (reference >> 32) as u32,
        Vec::new(),
    )?;
    let experience = game.field::<u8>(technology, EXPERIENCE)?;
    let bonus = if experience == 0 {
        0
    } else {
        game.field(slot.template, EXPERIENCE_BONUS)?
    };
    rows.push(
        Row::EXPERIENCE,
        bonus,
        i64::from(experience),
        0,
        0,
        Vec::new(),
    )?;
    for source in game.pointers(technology, IDEAS)? {
        let raw = game.field(source, 0x38)?;
        if raw != 0 {
            let idea = game.pointer(source, 0x40)?;
            game.check(idea, IDEA, "native research idea source type mismatch")?;
            rows.push(
                Row::IDEA_SOURCE,
                raw,
                0,
                0,
                0,
                game.text(idea + IDEA_TOKEN)?,
            )?;
        }
    }
    let scripts = game.array(technology, SCRIPTS, 40)?;
    for index in 0..scripts.count {
        let entry = scripts
            .element(index, 40)
            .ok_or("invalid native research script source")?;
        let raw = game.field(game.pointer(entry, 0)?, 0x30)?;
        if raw != 0 {
            rows.push(Row::SCRIPT_SOURCE, raw, 0, 0, 0, game.text(entry + 8)?)?;
        }
    }
    Ok(())
}

fn licensed(game: &Game, country: usize, technology: usize) -> Result<bool> {
    let equipment = game.pointers(technology, EQUIPMENT)?;
    if !equipment.is_empty() {
        let production = game.pointer(country, COUNTRY_PRODUCTION)?;
        for variant in game.pointers(production, PRODUCTION_LICENSES)? {
            game.check(
                variant,
                EQUIPMENT_VARIANT,
                "native research licensed variant type mismatch",
            )?;
            if equipment.contains(&game.pointer(variant, VARIANT_DEFINITION)?) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn scientists(
    game: &Game,
    modifiers: &Modifiers,
    country: usize,
    technology: usize,
    rows: &mut Rows,
) -> Result<()> {
    let categories = game.array(technology, SCIENTIST_CATEGORIES, 4)?;
    rows.value(Row::SCIENTIST, i64::from(categories.count))?;
    if categories.count == 0 {
        return Ok(());
    }
    let status = game.pointer(country, COUNTRY_STATUS)?;
    game.check(
        status,
        PROGRAM_STATUS,
        "native research program status type mismatch",
    )?;
    let map = Block::<17>::read(game, status + SCIENTIST_MAP)?;
    for category in words(game, categories)? {
        let Some(entry) = scientist_category(game, &map, category)? else {
            rows.push(Row::SCIENTIST_CATEGORY, 0, 0, 0, category, Vec::new())?;
            continue;
        };
        rows.push(
            Row::SCIENTIST_CATEGORY,
            game.field(entry, 16)?,
            0,
            0,
            category,
            Vec::new(),
        )?;
        for source in game.pointers(entry, 24)? {
            game.check(source, SCIENTIST, "native research scientist type mismatch")?;
            let character = game.pointer(source, 8)?;
            let reference = game.reference(character, CHARACTER, ccharacter::REFERENCE_TYPE)?;
            if character == 0 || game.pointer(character, CHARACTER_SCIENTIST)? != source {
                return Err("native research scientist character mismatch");
            }
            let key = keys::SCIENTIST_RESEARCH_BONUS_FACTOR;
            let operands =
                modifiers.operands(game, key, b"MODIFIER_SCIENTIST_RESEARCH_BONUS_FACTOR")?;
            let value = lookup_at(game, source + SCIENTIST_MODIFIERS, key)?;
            rows.modified(
                Row::SCIENTIST_SOURCE,
                value,
                operands,
                category,
                (reference >> 32) as u32,
                game.text(character + CHARACTER_TOKEN)?,
            )?;
        }
    }
    Ok(())
}

fn scientist_category(game: &Game, map: &Block<17>, category: u32) -> Result<Option<usize>> {
    const BUCKET: usize = 48;
    let data = map.pointer(0)?;
    let mask = map.field::<u32>(12)?;
    let overflow = map.field::<u8>(16)?;
    if data == 0 || !mask.checked_add(1).is_some_and(u32::is_power_of_two) {
        return Err("invalid native research scientist map");
    }
    let mut hash = (category >> 16 ^ category).wrapping_mul(0x45d9f3b);
    hash = (hash >> 16 ^ hash).wrapping_mul(0x45d9f3b);
    hash = (hash >> 16 ^ hash) & mask;
    for distance in 0..=u32::from(overflow) {
        let offset = (hash + distance) as usize * BUCKET;
        let entry = data
            .checked_add(offset)
            .ok_or("native research scientist bucket overflow")?;
        let probe = game.field::<u8>(entry, 4)?;
        if u32::from(probe) <= distance {
            break;
        }
        if game.field::<u32>(entry, 8)? == category {
            return Ok(Some(entry));
        }
    }
    Ok(None)
}
