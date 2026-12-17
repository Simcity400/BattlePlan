
use engine_native::cunit_leader::{CommanderLearningTrait, CommanderTrait};
use engine_native_memory::memory::Raw;
use engine_native_memory::{Memory, cpdx_array::Array, read};
use engine_native::{ccharacter, cunit_leader};
use engine_native_parts::{cnavy_leader, cunit_leader_skill, cunit_leader_trait};
use engine_sites::Rva;

pub const LEARNING_THRESHOLD_RVA: Rva = Rva(0x033e_4ce0);

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct CommanderPortraitModifier {
    pub source: u8,
    pub id: u32,
    pub value: i64,
    pub metadata_flags: u32,
    pub category_mask: u32,
    pub feature_selector: u32,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct CommanderPortraitTooltip {
    pub source: u8,
    pub bucket: u32,
    pub key: u32,
    pub text_start: usize,
    pub text_len: usize,
}

pub const SKILL_DATABASE_RVA: Rva = Rva(0x033d_d518);

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct PortraitEntry {
    pub role: u32,
    pub size: u32,
    pub is_set: u8,
    pub kind: u32,
    pub text_start: usize,
    pub text_len: usize,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Presentation {
    pub character: u64,
    pub character_state: u8,
    pub character_country: u32,
    pub character_gender: u32,
    pub character_role_leader: u64,
    pub character_fallback_leader: u64,
    pub character_role_source: u8,
    pub fallback_text: [Vec<u8>; 3],
    pub fallback_text_len: [usize; 3],
    pub portraits: Vec<PortraitEntry>,
    pub portraits_len: usize,
    pub portrait_text: Vec<u8>,
    pub portrait_text_len: usize,
    pub role_traits: Vec<CommanderTrait>,
    pub role_traits_len: usize,
    pub role_trait_text: Vec<u8>,
    pub role_trait_text_len: usize,
}

impl Presentation {
    pub fn copied(&self) -> std::io::Result<Self> {
        use engine_allocation::copy_vec;
        let [first, second, third] = &self.fallback_text;
        Ok(Self {
            fallback_text: [copy_vec(first)?, copy_vec(second)?, copy_vec(third)?],
            portraits: copy_vec(&self.portraits)?,
            portrait_text: copy_vec(&self.portrait_text)?,
            role_traits: copy_vec(&self.role_traits)?,
            role_trait_text: copy_vec(&self.role_trait_text)?,
            ..*self
        })
    }

    pub fn allocated_bytes(&self) -> usize {
        self.fallback_text.iter().map(Vec::capacity).sum::<usize>()
            + self.portrait_text.capacity()
            + self.role_trait_text.capacity()
            + self.portraits.capacity() * size_of::<PortraitEntry>()
            + self.role_traits.capacity() * size_of::<CommanderTrait>()
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SkillDefinition {
    pub present: u8,
    pub valid: u8,
    pub level: i32,
    pub required_experience: i32,
    pub category: i32,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Row {
    pub commander: u64,
    pub country: u32,
    pub category: i32,
    pub experience: i64,
    pub skills: [i32; 5],
    pub skill_definitions: [SkillDefinition; 5],
    pub next_skill: SkillDefinition,
    pub name: Vec<u8>,
    pub name_len: usize,
    pub description: Vec<u8>,
    pub description_len: usize,
    pub presentation: Presentation,
    pub traits: Vec<CommanderTrait>,
    pub traits_len: usize,
    pub trait_text: Vec<u8>,
    pub trait_text_len: usize,
    pub timed_traits: [usize; 2],
    pub learning_traits: Vec<CommanderLearningTrait>,
    pub learning_traits_len: usize,
    pub learning_text: Vec<u8>,
    pub learning_text_len: usize,
    pub learning_threshold: i64,
    pub modifiers: Vec<CommanderPortraitModifier>,
    pub modifiers_len: usize,
    pub modifier_feature_flags: u32,
    pub modifier_callback_kind: u8,
    pub tooltips: Vec<CommanderPortraitTooltip>,
    pub tooltips_len: usize,
    pub tooltip_text: Vec<u8>,
    pub tooltip_text_len: usize,
}

impl Row {
    pub fn allocated_bytes(&self) -> usize {
        self.name.capacity()
            + self.description.capacity()
            + self.trait_text.capacity()
            + self.learning_text.capacity()
            + self.tooltip_text.capacity()
            + self.presentation.allocated_bytes()
            + self.traits.capacity() * size_of::<CommanderTrait>()
            + self.learning_traits.capacity() * size_of::<CommanderLearningTrait>()
            + self.modifiers.capacity() * size_of::<CommanderPortraitModifier>()
            + self.tooltips.capacity() * size_of::<CommanderPortraitTooltip>()
    }
}

pub fn capture(
    memory: &impl Memory,
    base: usize,
    handle: u64,
    timed_traits: &mut Vec<cunit_leader::TimedTrait>,
    timed_len: &mut usize,
) -> Result<Row, &'static str> {
    if handle == 0 {
        return Ok(Row::default());
    }
    let r = Reader { memory, base };
    let pointer = engine_native_parts::creference_registry::resolve(memory, base, handle)?
        .ok_or("naval commander reference unresolved")?;
    r.vtable(pointer, cnavy_leader::VTABLE_RVA)?;
    if r.leader(pointer)? != handle {
        return Err("naval commander identity mismatch");
    }
    let mut row = Row {
        commander: handle,
        country: r.field(pointer, 0x120)?,
        category: r.field(pointer, cunit_leader::CATEGORY)?,
        experience: r.field(pointer, cunit_leader::EXPERIENCE)?,
        learning_threshold: r.field(r.global(LEARNING_THRESHOLD_RVA)?, 0)?,
        ..Row::default()
    };
    row.name_len = r.text(pointer, cunit_leader::NAME, &mut row.name)?;
    (row.modifier_feature_flags, row.modifier_callback_kind) = capture_modifier_gate(memory, base)?;
    row.description_len = r.text(pointer, 0x60, &mut row.description)?;
    row.presentation = capture_presentation(memory, base, pointer)?;
    for (index, offset) in [cunit_leader::SKILL, 0xf70, 0xf80, 0xf90, 0xfa0]
        .into_iter()
        .enumerate()
    {
        let definition = r.pointer(pointer, offset)?;
        row.skill_definitions[index] = r.skill(definition)?;
        if definition != 0 {
            r.accumulator(definition, 0x20, index as u8, &mut row)?;
        }
    }
    row.skills[0] = row.skill_definitions[0].level;
    for (index, offset) in [
        cnavy_leader::ATTACK,
        cnavy_leader::DEFENSE,
        cnavy_leader::MANEUVERING,
        cnavy_leader::COORDINATION,
    ]
    .into_iter()
    .enumerate()
    {
        row.skills[index + 1] = r.field(pointer, offset)?;
    }
    row.next_skill = r.next_skill(row.skills[0], row.category)?;
    (row.traits_len, row.trait_text_len) =
        r.traits(pointer, &mut row.traits, &mut row.trait_text)?;
    let timed = r.array(
        pointer,
        cunit_leader::TIMED_TRAIT_DATA,
        cunit_leader::TIMED_TRAIT_STRIDE,
    )?;
    let start = *timed_len;
    let end = start
        .checked_add(timed.count as usize)
        .ok_or("naval commander timed trait demand overflow")?;
    if timed_traits.len() < end {
        engine_allocation::resize_default(timed_traits, end)
            .map_err(|_| "collector allocation failed")?;
    }
    if let Err(reason) = cunit_leader::read_timed_traits(memory, base, timed, |value| {
        timed_traits[*timed_len] = value;
        *timed_len += 1;
    }) {
        *timed_len = start;
        return Err(reason);
    }
    row.timed_traits = [start, timed.count as usize];
    let learning = r.array(pointer, cunit_leader::TRAIT_EXPERIENCE_DATA, 16)?;
    engine_allocation::resize_default(&mut row.learning_traits, learning.count as usize)
        .map_err(|_| "commander learning allocation failed")?;
    row.learning_traits_len = learning.count as usize;
    for index in 0..learning.count {
        let entry = learning
            .element(index, 16)
            .ok_or("naval learning address overflow")?;
        let definition = r.pointer(entry, 0)?;
        r.vtable(definition, cunit_leader_trait::VTABLE_RVA)?;
        let start = row.learning_text_len;
        let len = r.text(
            definition,
            cunit_leader_trait::TOKEN,
            &mut row.learning_text,
        )?;
        row.learning_traits[index as usize] = CommanderLearningTrait {
            token_id: r.field(definition, cunit_leader_trait::TOKEN_ID)?,
            definition_ordinal: r.field(definition, cunit_leader_trait::ORDINAL)?,
            required_experience: r.field(definition, cunit_leader_trait::REQUIRED_EXPERIENCE)?,
            experience: r.field(entry, 8)?,
            token_start: start,
            token_len: len,
        };
        row.learning_text_len += len;
    }
    Ok(row)
}

pub fn capture_presentation(
    memory: &impl Memory,
    base: usize,
    pointer: usize,
) -> Result<Presentation, &'static str> {
    let r = Reader { memory, base };
    r.leader(pointer)?;
    let mut row = Presentation {
        character: r.field(pointer, cunit_leader::CHARACTER_TYPE)?,
        ..Presentation::default()
    };
    if row.character != 0 {
        row.character_state = 1;
        if let Some(character) = engine_native_parts::creference_registry::resolve(memory, base, row.character)? {
            r.vtable(character, ccharacter::VTABLE_RVA)?;
            if row.character as u32 != ccharacter::REFERENCE_TYPE
                || r.field::<u64>(character, ccharacter::TYPE)? != row.character
            {
                return Err("commander portrait character identity mismatch");
            }
            row.character_state = 2;
            row.character_country = r.field(character, ccharacter::COUNTRY)?;
            row.character_gender = r.field(character, 0x70)?;
            let live = (|| {
                let portraits = r.array(character, ccharacter::PORTRAIT_DATA, 0x38)?;
                engine_allocation::resize_default(&mut row.portraits, portraits.count as usize)
                    .map_err(|_| "commander portrait allocation failed")?;
                row.portraits_len = portraits.count as usize;
                for index in 0..portraits.count {
                    let entry = portraits
                        .element(index, 0x38)
                        .ok_or("commander portrait address overflow")?;
                    let start = row.portrait_text_len;
                    let len = r.text(entry, 0x10, &mut row.portrait_text)?;
                    row.portraits[index as usize] = PortraitEntry {
                        role: r.field(entry, 0)?,
                        size: r.field(entry, 4)?,
                        is_set: r.field(entry, 8)?,
                        kind: r.field(entry, 0xc)?,
                        text_start: start,
                        text_len: len,
                    };
                    row.portrait_text_len += len;
                }
                Ok(())
            })();
            let array = character.wrapping_add(ccharacter::PORTRAIT_DATA);
            engine_native_politics::portrait_cache::settled(array, live, |image| {
                let count = engine_native_memory::cpdx_array::Array::from_header(image.header, 0x38)
                    .ok_or("commander array invalid")?
                    .count as usize;
                if count != image.entries().len() {
                    return Err("character portrait pre-image incomplete");
                }
                engine_allocation::resize_default(&mut row.portraits, count)
                    .map_err(|_| "commander portrait allocation failed")?;
                row.portraits_len = count;
                row.portrait_text.clear();
                row.portrait_text_len = 0;
                for (index, entry) in image.entries().iter().enumerate() {
                    let text = image.identity(index)?;
                    let start = row.portrait_text_len;
                    engine_allocation::resize(&mut row.portrait_text, start + text.len(), 0)
                        .map_err(|_| "commander text allocation failed")?;
                    row.portrait_text[start..].copy_from_slice(text);
                    let field =
                        |at: usize| u32::from_le_bytes(entry.head[at..at + 4].try_into().unwrap());
                    row.portraits[index] = PortraitEntry {
                        role: field(0),
                        size: field(4),
                        is_set: entry.head[8],
                        kind: field(0xc),
                        text_start: start,
                        text_len: text.len(),
                    };
                    row.portrait_text_len += text.len();
                }
                Ok(())
            })?;
            let direct = r.pointer(character, ccharacter::UNIT_LEADER)?;
            row.character_fallback_leader = r.field(character, 0xc8)?;
            let role = if direct != 0 {
                row.character_role_source = 1;
                Some(direct)
            } else {
                let role = engine_native_parts::creference_registry::resolve(
                    memory,
                    base,
                    row.character_fallback_leader,
                )?;
                if role.is_some() {
                    row.character_role_source = 2;
                }
                role
            };
            if let Some(role) = role {
                row.character_role_leader = r.leader(role)?;
                (row.role_traits_len, row.role_trait_text_len) =
                    r.traits(role, &mut row.role_traits, &mut row.role_trait_text)?;
            }
        }
    }
    if row.character_state != 2 {
        for (index, offset) in [0xc0, 0xe0, 0x100].into_iter().enumerate() {
            row.fallback_text_len[index] =
                r.text(pointer, offset, &mut row.fallback_text[index])?;
        }
    }
    Ok(row)
}

pub fn capture_next_skill(
    memory: &impl Memory,
    base: usize,
    level: i32,
    category: i32,
) -> Result<SkillDefinition, &'static str> {
    Reader { memory, base }.next_skill(level, category)
}

struct Reader<'a, M> {
    memory: &'a M,
    base: usize,
}
impl<M: Memory> Reader<'_, M> {
    fn field<T: Raw>(&self, p: usize, o: usize) -> Result<T, &'static str> {
        p.checked_add(o)
            .and_then(|a| read(self.memory, a))
            .ok_or("commander field unreadable or overflow")
    }
    fn pointer(&self, p: usize, o: usize) -> Result<usize, &'static str> {
        usize::try_from(self.field::<u64>(p, o)?).map_err(|_| "commander pointer overflow")
    }
    fn global(&self, key: Rva) -> Result<usize, &'static str> {
        engine_sites::at(self.base, key).ok_or("commander site withheld")
    }
    fn vtable(&self, p: usize, rva: Rva) -> Result<(), &'static str> {
        if engine_sites::at(self.base, rva).map(|v| v as u64) != Some(self.field(p, 0)?) {
            return Err("commander field unreadable or overflow");
        }
        Ok(())
    }
    fn leader(&self, p: usize) -> Result<u64, &'static str> {
        let vtable = self.field::<u64>(p, 0)?;
        if engine_sites::which(
            self.base,
            vtable as usize,
            &[
                cunit_leader::VTABLE_RVA,
                engine_native::carmy_leader::VTABLE_RVA,
                cnavy_leader::VTABLE_RVA,
                engine_native_parts::coperative_leader_layout::VTABLE_RVA,
            ],
        )
        .is_none()
        {
            return Err("commander leader vtable mismatch");
        }
        let handle = self.field::<u64>(p, cunit_leader::TYPE)?;
        if handle as u32 != cunit_leader::REFERENCE_TYPE || handle >> 32 == 0 {
            return Err("commander leader reference invalid");
        }
        Ok(handle)
    }
    fn array(&self, p: usize, o: usize, s: usize) -> Result<Array, &'static str> {
        p.checked_add(o)
            .and_then(|a| Array::read(self.memory, a, s))
            .ok_or("commander array invalid")
    }
    fn text(&self, p: usize, o: usize, output: &mut Vec<u8>) -> Result<usize, &'static str> {
        let a = p.checked_add(o).ok_or("commander text overflow")?;
        let h: [u8; 32] = self.field(a, 0)?;
        let len = usize::try_from(u64::from_le_bytes(h[16..24].try_into().unwrap()))
            .map_err(|_| "commander text length overflow")?;
        let cap = u64::from_le_bytes(h[24..].try_into().unwrap());
        if cap < 15 || len as u64 > cap || len > isize::MAX as usize {
            return Err("commander text header invalid");
        }
        let source = if cap == 15 {
            a
        } else {
            usize::try_from(u64::from_le_bytes(h[..8].try_into().unwrap()))
                .map_err(|_| "commander text pointer overflow")?
        };
        if source == 0 || self.field::<u8>(source, len)? != 0 {
            return Err("commander text unreadable");
        }
        let start = output.len();
        let end = start
            .checked_add(len)
            .ok_or("commander text length overflow")?;
        engine_allocation::resize(output, end, 0)
            .map_err(|_| "commander text allocation failed")?;
        if !engine_native_memory::read_slice(self.memory, source, &mut output[start..end]) {
            output.truncate(start);
            return Err("commander text unreadable");
        }
        Ok(len)
    }
    fn traits(
        &self,
        p: usize,
        output: &mut Vec<CommanderTrait>,
        text: &mut Vec<u8>,
    ) -> Result<(usize, usize), &'static str> {
        let a = self.array(p, cunit_leader::TRAIT_DATA, 8)?;
        engine_allocation::resize_default(output, a.count as usize)
            .map_err(|_| "commander trait allocation failed")?;
        let mut used = 0;
        for index in 0..a.count {
            let entry = a
                .element(index, 8)
                .ok_or("commander trait address overflow")?;
            let t = self.pointer(entry, 0)?;
            self.vtable(t, cunit_leader_trait::VTABLE_RVA)?;
            let len = self.text(t, cunit_leader_trait::TOKEN, text)?;
            output[index as usize] = CommanderTrait {
                token_id: self.field(t, cunit_leader_trait::TOKEN_ID)?,
                definition_ordinal: self.field(t, cunit_leader_trait::ORDINAL)?,
                kind: self.field(t, cunit_leader_trait::KIND)?,
                relevant: self.field(t, 0xa74)?,
                token_start: used,
                token_len: len,
            };
            used += len;
        }
        Ok((a.count as usize, used))
    }
    fn skill(&self, p: usize) -> Result<SkillDefinition, &'static str> {
        if p == 0 {
            return Ok(SkillDefinition::default());
        }
        self.vtable(p, cunit_leader_skill::VTABLE_RVA)?;
        Ok(SkillDefinition {
            present: 1,
            valid: self.field(p, cunit_leader_skill::VALID)?,
            level: self.field(p, cunit_leader_skill::LEVEL)?,
            required_experience: self.field(p, cunit_leader_skill::REQUIRED_EXPERIENCE)?,
            category: self.field(p, cunit_leader_skill::CATEGORY)?,
        })
    }
    fn next_skill(&self, level: i32, category: i32) -> Result<SkillDefinition, &'static str> {
        if !(0..4).contains(&category) {
            return Err("commander skill category invalid");
        }
        let db = self.pointer(self.global(SKILL_DATABASE_RVA)?, 0)?;
        let offset = 0xe8 + category as usize * 0x18;
        let a = self.array(db, offset, 8)?;
        if a.count == 0 {
            return Err("commander skill database bound invalid");
        }
        let next = level.wrapping_add(1);
        let index = if next > 0 && (next as u32) < a.count {
            next as u32
        } else {
            0
        };
        let p = self.pointer(
            a.element(index, 8)
                .ok_or("commander skill index overflow")?,
            0,
        )?;
        self.skill(p)
    }
    fn accumulator(
        &self,
        p: usize,
        offset: usize,
        source: u8,
        row: &mut Row,
    ) -> Result<(), &'static str> {
        let address = p
            .checked_add(offset)
            .ok_or("commander modifier address overflow")?;
        let a = self.array(address, 0, 16)?;
        let required = row
            .modifiers_len
            .checked_add(a.count as usize)
            .ok_or("commander modifier demand overflow")?;
        engine_allocation::resize_default(&mut row.modifiers, required)
            .map_err(|_| "commander modifier allocation failed")?;
        let mut previous = 0;
        for index in 0..a.count {
            let p = a
                .element(index, 16)
                .ok_or("commander modifier index overflow")?;
            let id = self.field(p, 0)?;
            if id == 0 || id <= previous {
                return Err("commander modifier keys invalid");
            }
            previous = id;
            let [metadata_flags, category_mask, feature_selector] =
                capture_modifier_metadata(self.memory, self.base, id)?;
            row.modifiers[row.modifiers_len] = CommanderPortraitModifier {
                source,
                id,
                value: self.field(p, 8)?,
                metadata_flags,
                category_mask,
                feature_selector,
            };
            row.modifiers_len += 1;
        }
        let h: [u8; 17] = self.field(address, 0x70)?;
        let data = usize::try_from(u64::from_le_bytes(h[..8].try_into().unwrap()))
            .map_err(|_| "commander tooltip pointer overflow")?;
        let count = u32::from_le_bytes(h[8..12].try_into().unwrap());
        let capacity = u32::from_le_bytes(h[12..16].try_into().unwrap());
        if count > capacity {
            return Err("commander tooltip capacity exceeded");
        }
        let required = row
            .tooltips_len
            .checked_add(count as usize)
            .ok_or("commander tooltip demand overflow")?;
        engine_allocation::resize_default(&mut row.tooltips, required)
            .map_err(|_| "commander tooltip allocation failed")?;
        if data == 0 {
            if count != 0 {
                return Err("commander live tooltip has null storage");
            }
        } else {
            let span = capacity
                .checked_add(h[16] as u32)
                .and_then(|n| n.checked_add(1))
                .ok_or("commander tooltip span overflow")?;
            let mut seen = 0;
            for bucket in 0..span {
                let entry = data
                    .checked_add(bucket as usize * 0x28)
                    .ok_or("commander tooltip address overflow")?;
                match self.field::<u8>(entry, 4)? {
                    0 => continue,
                    255 => return Err("commander tooltip premature sentinel"),
                    _ => {}
                }
                if seen == count {
                    return Err("commander tooltip occupied count mismatch");
                }
                seen += 1;
                let start = row.tooltip_text_len;
                let len = self.text(entry, 8, &mut row.tooltip_text)?;
                row.tooltips[row.tooltips_len] = CommanderPortraitTooltip {
                    source,
                    bucket,
                    key: self.field(entry, 0)?,
                    text_start: start,
                    text_len: len,
                };
                row.tooltips_len += 1;
                row.tooltip_text_len += len;
            }
            if seen != count {
                return Err("commander tooltip occupied count mismatch");
            }
        }
        Ok(())
    }
}

pub(crate) fn capture_modifier_metadata(
    memory: &impl Memory,
    base: usize,
    key: u32,
) -> Result<[u32; 3], &'static str> {
    use engine_native_parts::modifier_definition as md;
    let root = engine_sites::at(base, md::TABLE_RVA).ok_or("commander metadata root withheld")?;
    let table = read::<u64>(memory, root)
        .filter(|&p| p != 0)
        .ok_or("commander metadata root unreadable")?;
    let displacement = (key as i32 as isize)
        .checked_mul(md::STRIDE as isize)
        .ok_or("commander metadata index overflow")?;
    let address = usize::try_from(table)
        .ok()
        .and_then(|p| p.checked_add_signed(displacement))
        .and_then(|p| p.checked_add(md::FLAGS))
        .ok_or("commander metadata address overflow")?;
    let bytes = read::<[u8; 12]>(memory, address).ok_or("commander metadata unreadable")?;
    Ok(std::array::from_fn(|i| {
        u32::from_le_bytes(bytes[i * 4..i * 4 + 4].try_into().unwrap())
    }))
}

pub(crate) fn capture_modifier_gate(
    memory: &impl Memory,
    base: usize,
) -> Result<(u32, u8), &'static str> {
    use engine_native_parts::modifier_definition as md;
    let callback_address = engine_sites::at(base, md::ELIGIBILITY_CALLBACK_RVA)
        .ok_or("commander modifier callback withheld")?;
    let flags_address = engine_sites::at(base, md::TRADE_FEATURE_FLAGS_RVA)
        .ok_or("commander modifier flags withheld")?;
    let callback =
        read::<u64>(memory, callback_address).ok_or("commander modifier callback unreadable")?;
    let kind = if callback == 0 {
        0
    } else if engine_sites::at(base, md::ELIGIBILITY_FLAGS_GETTER_RVA).map(|p| p as u64)
        == Some(callback)
    {
        1
    } else {
        return Err("commander modifier callback unsupported");
    };
    let flags =
        read::<u32>(memory, flags_address).ok_or("commander modifier feature flags unreadable")?;
    Ok((flags, kind))
}
