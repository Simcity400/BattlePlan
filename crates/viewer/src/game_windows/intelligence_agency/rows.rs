use super::{AgencyContent, Operation, Shown};
use dashboard_text::catalogue::{self, View};
use replay_data::rows::{AgencyUpgradeLevelRow, IntelligenceAgencyRow, OperationRow, TableId, tables};
use replay_frame::frame::DecodedFrame;
use serde::Serialize;
use std::{collections::HashMap, io};

pub struct Tags {
    slots: HashMap<u32, u32>,
    tags: HashMap<u32, String>,
}

impl Tags {
    pub fn read(frame: &DecodedFrame) -> io::Result<Self> {
        let countries = frame.complete::<tables::Countries>()?;
        let links = frame.complete::<tables::CountryLinks>()?;
        let slots = dashboard_text::metadata::link_slots(links);
        let mut tags = HashMap::with_capacity(countries.len());
        for row in countries {
            if let Ok(tag) = std::str::from_utf8(&row.tag)
                && !tag.is_empty()
                && !tag.contains('\0')
            {
                tags.entry(row.canonical_slot).or_insert_with(|| tag.to_owned());
            }
        }
        Ok(Self { slots, tags })
    }

    pub fn slot(&self, raw: u32) -> Option<u32> {
        self.slots.get(&raw).copied()
    }

    pub fn tag(&self, raw: u32) -> Option<String> {
        self.slot(raw).and_then(|slot| self.tags.get(&slot).cloned())
    }

}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpgradeItem {
    pub ordinal: u32,
    pub branch: Option<String>,
    pub token: Option<String>,
    pub level: i32,
    pub name: Option<String>,
    pub missing: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Upgrades {
    pub unavailable: Option<String>,
    pub items: Vec<UpgradeItem>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Agency {
    pub name: Option<String>,
    pub name_missing: Option<String>,
    pub defense_raw: String,
    pub defense_text: Option<String>,
    pub active_count: i32,
    pub maximum: i32,
    pub upgrades: Option<Upgrades>,
}

pub fn upgrades(rows: &[&AgencyUpgradeLevelRow], tokens: &HashMap<u32, String>, content: Option<&AgencyContent>) -> Upgrades {
    let mut items: Vec<(UpgradeItem, bool)> = rows
        .iter()
        .map(|row| {
            let authenticated = row.identity_status == engine_native_intelligence::agency_upgrade_levels::AUTHENTICATED;
            let branch = row.branch_token.and_then(|token| tokens.get(&token).cloned());
            let token = row.upgrade_token.and_then(|token| tokens.get(&token).cloned());
            let name = match (authenticated, content, branch.as_deref(), token.as_deref()) {
                (false, ..) => Err(format!("Acquired upgrade identity refused: {}", engine_native_intelligence::agency_upgrade_levels::status_name(row.identity_status))),
                (true, Some(content), Some(branch), Some(token)) => content.upgrade_name(branch, token),
                (true, None, ..) => Err("Acquired upgrade content unavailable".to_owned()),
                _ => Err("Acquired upgrade branch or definition token not recorded".to_owned()),
            };
            (UpgradeItem { ordinal: row.ordinal, branch, token, level: row.level, name: name.as_ref().ok().cloned(), missing: name.err() }, authenticated)
        })
        .collect();
    items.sort_by_key(|(item, _)| item.ordinal);
    let unavailable = if items.iter().any(|(_, authenticated)| !authenticated) {
        Some("Acquired agency levels contain unauthenticated identities".to_owned())
    } else if items.iter().enumerate().any(|(at, (item, _))| item.ordinal as usize != at) {
        Some("Acquired agency list has missing or repeated ordinals".to_owned())
    } else {
        None
    };
    Upgrades { unavailable, items: items.into_iter().map(|(item, _)| item).collect() }
}

fn stored_name(row: &IntelligenceAgencyRow) -> Option<String> {
    std::str::from_utf8(content_reader_parser::parser::c_string(&row.name)).ok().and_then(|name| dashboard_text::catalogue::plain_text(name).ok())
}

pub fn agency(frame: &DecodedFrame, row: &IntelligenceAgencyRow, content: Option<&AgencyContent>) -> Agency {
    let tokens = tokens(frame);
    let levels = frame.complete::<tables::AgencyUpgradeLevels>().ok().map(|rows| {
        let held: Vec<_> = rows.iter().filter(|level| level.country == row.country).collect();
        upgrades(&held, &tokens, content)
    });
    let name = stored_name(row).ok_or_else(|| "The stored agency name has bytes that are not text".to_owned());
    Agency {
        name: name.as_ref().ok().cloned(),
        name_missing: name.err(),
        defense_raw: row.defense_raw.to_string(),
        defense_text: content.and_then(|content| content.defense(row.defense_raw).ok()),
        active_count: row.active_count,
        maximum: row.unknown_f0 as i32,
        upgrades: levels,
    }
}

pub fn upgrade_in_progress(frame: &DecodedFrame, row: &IntelligenceAgencyRow, content: Option<&AgencyContent>) -> Result<Option<String>, String> {
    use engine_native_intelligence::agency_upgrade_levels::{AUTHENTICATED, NULL_DEFINITION, status_name};
    use replay_data::rows::Recorded;
    let status = match row.upgrade_identity_status {
        Recorded::Value(status) => status,
        Recorded::NotRecorded => return Err("Not recorded: this recording predates the reading of which upgrade is in progress.".to_owned()),
    };
    if status == NULL_DEFINITION {
        return Ok(None);
    }
    if status != AUTHENTICATED {
        return Err(format!("Not recorded: the recorder refused the upgrade in progress: {}.", status_name(status)));
    }
    let tokens = tokens(frame);
    let spelled = |token: Recorded<Option<u32>>| match token {
        Recorded::Value(Some(token)) => tokens.get(&token).cloned(),
        _ => None,
    };
    let (Some(branch), Some(token)) = (spelled(row.upgrade_branch_token), spelled(row.upgrade_token)) else {
        return Err("Not recorded: the upgrade in progress has no key in the recorded lexicon.".to_owned());
    };
    let name = content.ok_or_else(|| "Not recorded: the agency upgrade definitions are unavailable.".to_owned())?.upgrade_name(&branch, &token)?;
    Ok(Some(match row.upgrade_level {
        Recorded::Value(Some(level)) => format!("{name} {level}"),
        _ => name,
    }))
}

fn tokens(frame: &DecodedFrame) -> HashMap<u32, String> {
    frame.complete::<tables::LexicalTokens>().into_iter().flatten().filter_map(|row| {
        let text = std::str::from_utf8(&row.literal).ok().filter(|text| !text.is_empty())?;
        Some((row.token, text.to_owned()))
    }).collect()
}

pub fn preparation_ratio(row: &OperationRow) -> Option<i32> {
    let current = row.preparation_current;
    let ratio = if row.preparation_required == 0 {
        0
    } else if [i64::MIN, i64::MIN + 1, i64::MAX].contains(&current) {
        100_000
    } else {
        current.wrapping_mul(100_000).checked_div(row.preparation_required)?.clamp(0, 100_000)
    };
    Some(ratio as i32)
}

pub fn running(frame: &DecodedFrame, country: u32, tags: &Tags, content: Result<&AgencyContent, &str>, warnings: &mut Vec<String>) -> io::Result<Vec<Operation>> {
    let rows = frame.complete::<tables::Operations>()?;
    let tokens = tokens(frame);
    warnings.extend(missing(frame, TableId::LexicalTokens));
    let unnamed = rows.iter().filter(|row| !tokens.contains_key(&row.definition_token)).count();
    if unnamed != 0 && frame.complete::<tables::LexicalTokens>().is_ok() {
        warnings.push(format!("{unnamed} operations name a definition token with no recorded text"));
    }
    let owner = tags.slot(country);
    Ok(rows.iter().filter(|row| row.terminal == 0 && owner.is_some() && tags.slot(row.owner) == owner).map(|row| {
        let token = tokens.get(&row.definition_token).cloned();
        let (name, sprite) = operation_type(token.as_deref(), content);
        Operation {
            token, name, sprite, target: tags.tag(row.target), required: row.assigned_slots, duration_days: row.duration_days,
            preparing: preparation_ratio(row).is_some_and(|ratio| ratio < super::FULL_PREPARATION),
        }
    }).collect())
}

fn operation_type(token: Option<&str>, content: Result<&AgencyContent, &str>) -> (Shown, Shown) {
    let result = (|| {
        let token = token.ok_or("Not recorded: the operation's definition token has no recorded text.")?;
        let content = content?;
        let definition = content.operations.as_ref().map_err(String::as_str)?.operation(token)?
            .ok_or_else(|| format!("Recorded content does not define operation {token}."))?;
        let name = catalogue::localised_with(&content.localisation, &definition.name, &[], View::Plain);
        let sprite = if definition.sprite.is_empty() { Err(format!("Operation {token} authors no icon")) } else { Ok(definition.sprite.clone()) };
        Ok::<_, String>((name, sprite))
    })();
    result.unwrap_or_else(|why| (Err(why.clone()), Err(why)))
}

pub fn missing(frame: &DecodedFrame, table: TableId) -> Option<String> {
    dashboard_text::scope::unread(table, &frame.tables[table.index()])
}
