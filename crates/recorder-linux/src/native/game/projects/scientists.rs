use super::super::{
    appearance::CHARACTER,
    equipment::visit_entries,
    politics::{COUNTRY_CHARACTERS, COUNTRY_ROSTER},
};
use super::{Array, Block, Country, Game, Recorded, Result, Rva, Snapshot, TableId, TableRows};
use engine_characters::{scientist_roster, scientist_roster_entry};
use engine_native::{ccharacter, cscientist};
use engine_native_parts::scientist_skill_entry as skill;
use replay_data::{
    cadence,
    rows::{ScientistDailyRow, ScientistRow, ScientistSkillRow, ScientistTemplateOrigin},
};

pub(in crate::native::game) const SCIENTIST: Rva = Rva(0x435f998);
pub(in crate::native::game) const CHARACTER_SCIENTIST: usize = 0xf8;
pub(in crate::native::game) const MODIFIERS: usize = 0x58;
pub(super) const SKILLS: usize = 0x100;
pub(super) const INJURY_DAYS: usize = 0x124;
const SPECIALIZATIONS: Rva = Rva(0x435fb88);
const SKILL: Rva = Rva(0x435fbe8);
const TEMPLATE: Rva = Rva(0x435fc78);
const VISIBILITY_TEMPLATE: usize = 0x118;
const VISIBLE: usize = 0x80;
const ACTIVE: usize = 0x120;

pub(super) fn capture(
    game: &Game,
    countries: &[Country],
    hour: i32,
    full: bool,
    snapshot: &mut Snapshot,
) {
    let daily = cadence::should_walk(TableId::ScientistDaily, hour, full);
    let mut observations = Vec::new();
    let result = roster(game, countries, daily.then_some(&mut observations));
    snapshot.scheduled(TableId::ScientistDaily, hour, full, || {
        result.as_ref().map_err(|&reason| reason)?;
        observations.sort_unstable_by_key(|row| row.character);
        Ok(TableRows::ScientistDaily(observations))
    });
    snapshot.group([TableId::Scientists, TableId::ScientistSkills], result);
}

fn roster(
    game: &Game,
    countries: &[Country],
    mut daily: Option<&mut Vec<ScientistDailyRow>>,
) -> Result<[TableRows; 2]> {
    let mut scientists = Vec::new();
    let mut skills = Vec::new();
    for country in countries {
        let roster = game.pointer(country.pointer, COUNTRY_ROSTER)?;
        if roster == 0 {
            continue;
        }
        game.check(
            roster,
            COUNTRY_CHARACTERS,
            "native scientist roster type mismatch",
        )?;
        let pointers = game.pointers(roster, scientist_roster::ENTRIES)?;
        super::super::read_blocks::<{ INJURY_DAYS + 4 }>(
            game.pid,
            &pointers,
            |ordinal, pointer, body| {
                if body.pointer(0)? != game.site(SCIENTIST)?
                    || body.pointer(SKILLS - 8)? != game.site(SPECIALIZATIONS)?
                {
                    return Err("native scientist role type mismatch");
                }
                let owner = body.pointer(scientist_roster_entry::CHARACTER)?;
                let handle = game.reference(owner, CHARACTER, ccharacter::REFERENCE_TYPE)?;
                if owner == 0 || game.pointer(owner, CHARACTER_SCIENTIST)? != pointer {
                    return Err("native scientist roster character mismatch");
                }
                let character = (handle >> 32) as u32;
                let list = Array::from_header(body.field(SKILLS)?, skill::STRIDE)
                    .ok_or("invalid native scientist skills")?;
                let traits = Array::from_header(body.field(cscientist::TRAIT_DATA)?, 8)
                    .ok_or("invalid native scientist traits")?;
                let active = body.field::<u8>(ACTIVE)?;
                if active > 1 {
                    return Err("invalid native scientist active flag");
                }
                scientists.push(ScientistRow {
                    country: country.id,
                    character,
                    ordinal: ordinal as u32,
                    trait_count: traits.count as i32,
                    skill_count: list.count as i32,
                    active: Recorded::Value(Some(active)),
                });
                visit_entries::<{ skill::STRIDE }>(game, list, |ordinal, entry| {
                    if entry.pointer(8)? != game.site(SKILL)? {
                        return Err("native scientist skill type mismatch");
                    }
                    skills.push(ScientistSkillRow {
                        character,
                        ordinal,
                        token: entry.field(skill::TOKEN)?,
                        level: entry.field(skill::LEVEL)?,
                        experience_raw: entry.field(skill::EXPERIENCE)?,
                    });
                    Ok(())
                })?;
                if let Some(rows) = &mut daily {
                    let visibility = visibility(game, &body).ok();
                    rows.push(ScientistDailyRow {
                        character,
                        country: country.id,
                        injury_days: Recorded::Value(Some(body.field(INJURY_DAYS)?)),
                        template_visibility: Recorded::Value(
                            visibility.as_ref().map(|(state, _)| *state),
                        ),
                        template_origin: Recorded::Value(visibility.and_then(|(_, origin)| origin)),
                    });
                }
                Ok(())
            },
        )?;
    }
    scientists.sort_unstable_by_key(|row| row.character);
    if scientists
        .windows(2)
        .any(|pair| pair[0].character == pair[1].character)
    {
        return Err("duplicate native scientist character");
    }
    skills.sort_unstable_by_key(|row| (row.character, row.ordinal));
    Ok([
        TableRows::Scientists(scientists),
        TableRows::ScientistSkills(skills),
    ])
}

fn visibility(
    game: &Game,
    body: &Block<{ INJURY_DAYS + 4 }>,
) -> Result<(u8, Option<ScientistTemplateOrigin>)> {
    let template = body.pointer(VISIBILITY_TEMPLATE)?;
    if template == 0 {
        return Ok((0, None));
    }
    game.check(
        template,
        TEMPLATE,
        "native scientist visibility template type mismatch",
    )?;
    game.visible_origin(template + VISIBLE)
}
