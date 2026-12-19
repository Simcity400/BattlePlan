use super::{
    Block, CATEGORY, Character, Game, LEVEL, Recorded, Result, SKILL, SKILL_TYPE, TRAIT_DATA,
    TableRows, Traits, leader,
};
use engine_native::cname_group_member as naming;
use engine_sites::Rva;
use replay_data::rows::{CharacterOperativeRow, NameOperands};

const OPERATIVE_REFERENCE: usize = 0x100;
const NULL_SKILL: Rva = Rva(0x43ec7d0);
const CODENAME: usize = 0xec0;
const NAME_MEMBER: Rva = Rva(0x446e3f8);
const NAME_DATABASE: Rva = Rva(0x454db48);
const NAME_DATABASE_TYPE: Rva = Rva(0x446e4b8);
const NAME_GROUP: Rva = Rva(0x446e458);
const GROUP_BUCKETS: usize = 0x50;
const GROUP_BUCKET_COUNT: usize = 0x4c;
const GROUP_HASH: usize = 0x28;
const CODENAME_HASH: usize = 0x30;

impl Game {
    pub(super) fn character_operatives(
        &self,
        roster: &[Character],
        traits: &mut Traits,
    ) -> Result<TableRows> {
        let mut rows = Vec::new();
        for character in roster {
            let reference = character.body.field::<u64>(OPERATIVE_REFERENCE)?;
            if reference == 0 {
                continue;
            }
            let mut row = CharacterOperativeRow {
                character: character.id,
                reference,
                codename: Recorded::Value(None),
                name: Recorded::Value(None),
                ..Default::default()
            };
            if let Some(pointer) = self.operative_reference(reference)? {
                row.resolved = true;
                row.category = self.field(pointer, CATEGORY)?;
                row.owner = self.field(pointer, leader::OWNER)?;
                row.name = Recorded::Value(Some(self.text(pointer + leader::NAME)?));
                row.codename =
                    Recorded::Value(self.commander_codename(pointer, leader::KIND_OPERATIVE)?);
                let skill = self.pointer(pointer, SKILL)?;
                if skill != 0 {
                    let class = self.pointer(skill, 0)?;
                    if class != self.site(SKILL_TYPE)? && class != self.site(NULL_SKILL)? {
                        return Err("invalid native character operative skill type");
                    }
                    row.skill_level = Some(self.field(skill, LEVEL)?);
                }
                for item in self.pointers(pointer, TRAIT_DATA)? {
                    row.trait_definitions
                        .push(traits.read(self, item)?.1 as u32);
                }
            }
            rows.push(row);
        }
        Ok(TableRows::CharacterOperatives(rows))
    }

    pub(super) fn commander_codename(
        &self,
        pointer: usize,
        kind: u8,
    ) -> Result<Option<NameOperands>> {
        if !leader::has_codename(kind) {
            return Ok(None);
        }
        let member = pointer + CODENAME;
        let body = Block::<{ naming::FLAG_B + 1 }>::read(self, member)?;
        if body.pointer(0)? != self.site(NAME_MEMBER)? || body.field::<i32>(naming::TYPE)? != 2 {
            return Err("native operative codename type mismatch");
        }
        let group = body.text(self, member, naming::FIRST_NAME_TEXT)?;
        let mut custom = body.text(self, member, naming::OVERRIDE_NAME)?;
        let programmatic = body.0[naming::FLAG_B];
        if programmatic != 0
            && !custom.is_empty()
            && self.has_codename_group(body.field(CODENAME_HASH)?, &group)?
        {
            custom.clear();
        }
        Ok(Some(NameOperands {
            kind: 2,
            order: body.field(naming::ORDER)?,
            ordered: body.0[naming::FLAG_A],
            programmatic,
            group,
            custom,
        }))
    }

    fn has_codename_group(&self, hash: u32, expected: &[u8]) -> Result<bool> {
        let database = self.pointer(self.site(NAME_DATABASE)?, 0)?;
        self.check(
            database,
            NAME_DATABASE_TYPE,
            "native name database type mismatch",
        )?;
        let count = self.field::<u32>(database, GROUP_BUCKET_COUNT)?;
        let table = self.pointer(database, GROUP_BUCKETS)?;
        if count == 0 || table == 0 {
            return Err("invalid native operative name group buckets");
        }
        let mut node = self.pointer(table, (hash % count) as usize * 8)?;
        let mut visited = std::collections::HashSet::new();
        while node != 0 {
            if !visited.insert(node) {
                return Err("cycle in native operative name groups");
            }
            let group = self.pointer(node, 0)?;
            self.check(
                group,
                NAME_GROUP,
                "native operative name group type mismatch",
            )?;
            if self.field::<u32>(group, GROUP_HASH)? == hash
                && self.text(group + naming::GROUP_KEY)? == expected
            {
                return Ok(true);
            }
            node = self.pointer(node, 8)?;
        }
        Ok(false)
    }
}
