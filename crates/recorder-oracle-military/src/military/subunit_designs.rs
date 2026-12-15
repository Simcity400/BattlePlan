use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};

use content_reader_save::Save;
use replay_data::rows::{DesignCountryModifierRow, Recorded, SubunitDesignRow, TableId, tables};
use replay_frame::frame::DecodedFrame;

use super::{CountryContext, Report, TokenNames, complete, required_country_tag, tag_text};

const TABLE: &str = "SubunitDesigns";

pub fn compare(frame: &DecodedFrame, save: &Save, countries: &CountryContext<'_>, tokens: &TokenNames<'_>, report: &mut Report) -> io::Result<()> {
    let rows = complete::<tables::SubunitDesigns>(frame)?;
    if !report.refresh_is_current(TableId::SubunitDesigns, frame.hour) {
        report.limitation(replay_data::cadence::STAGGER_LIMITATION, TABLE);
        return Ok(());
    }
    let mut recorded = BTreeMap::<(Option<&[u8]>, &[u8]), &SubunitDesignRow>::new();
    for row in rows {
        let Some(&name) = tokens.get(&row.token) else {
            report.difference(format!("sub-unit design {}:{}", row.scope, row.token), row.token, "unresolved in the recorded lexical dictionary");
            continue;
        };
        let scope = if row.scope == SubunitDesignRow::GLOBAL { None } else { Some(required_country_tag(row.scope, &countries.links)?) };
        recorded.insert((scope, name), row);
    }
    let modifiers = frame.complete::<tables::DesignCountryModifiers>().ok();
    let modifier = |country: u32, key: u32| {
        modifiers.and_then(|rows| rows.binary_search_by_key(&(country, key), |row| (row.country, row.modifier)).ok().map(|at| &rows[at]))
    };
    let mut heights = BTreeSet::new();
    let mut compared = 0;
    for template in save.division_templates.values() {
        for unit in template.composition.values() {
            compared += 1;
            let label = format!("division template {} of {} sub-unit {}", template.template, tag_text(Some(&template.country)), String::from_utf8_lossy(unit));
            let own = recorded.get(&(Some(template.country.as_slice()), unit.as_slice())).copied();
            let global = recorded.get(&(None, unit.as_slice())).copied();
            let Some(row) = own.or(global) else {
                report.difference(label, "no recorded stat block", "the country's own stat block or the global definition");
                continue;
            };
            match (&row.adjusters, global.map(|global| &global.adjusters)) {
                (Recorded::NotRecorded, _) => report.difference(format!("{label}.adjusters"), "not recorded", "the sub-unit's own night, fort, river, amphibious, snow and terrain adjusters"),
                (Recorded::Value(own), Some(Recorded::Value(global))) if own.terrain.len() != global.terrain.len() => {
                    report.difference(format!("{label}.adjusters"), format!("{} terrain adjusters", own.terrain.len()), format!("{}, the global definition's", global.terrain.len()));
                }
                _ => {}
            }
            let Recorded::Value(key) = row.cost_modifier else {
                report.difference(format!("{label}.edit_cost_modifier"), "not recorded", "the sub-unit's edit cost key (+0x5f0)");
                continue;
            };
            if let (Some(own), Some(global)) = (own, global)
                && own.cost_modifier != global.cost_modifier
            {
                report.difference(format!("{label}.edit_cost_modifier"), format!("{:?}", own.cost_modifier), format!("{:?}, the global definition's", global.cost_modifier));
            }
            let (Some(_), Some(own)) = (modifiers, own) else {
                continue;
            };
            if heights.insert(own.scope) && modifier(own.scope, DesignCountryModifierRow::BRIGADE_HEIGHT).is_none_or(|row| row.failure != 0) {
                report.difference(format!("country {}.brigade_height", tag_text(Some(&template.country))), "absent or unreadable", "every country's division brigade height modifier");
            }
            if modifier(own.scope, key).is_some_and(|row| row.failure != 0) {
                report.difference(format!("{label}.edit_cost_factor"), "unreadable", "the country's design cost modifier for the sub-unit");
            }
        }
    }
    report.compared(TABLE, compared);
    report.limitation("the save holds no sub-unit stats, adjusters or country modifiers, so every saved template's sub-unit is checked for a recorded stat block, adjusters for every terrain the global definition has, an edit cost key and its country's readable designer modifiers, not for their values", TABLE);
    Ok(())
}

#[cfg(test)]
mod tests;
