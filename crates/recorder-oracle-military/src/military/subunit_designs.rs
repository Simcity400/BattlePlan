use std::{collections::BTreeSet, io};

use content_reader_save::Save;
use replay_data::rows::{SubunitDesignRow, TableId, tables};
use replay_frame::frame::DecodedFrame;

use super::{CountryContext, Report, TokenNames, complete, required_country_tag, tag_text};

const TABLE: &str = "SubunitDesigns";

pub fn compare(frame: &DecodedFrame, save: &Save, countries: &CountryContext<'_>, tokens: &TokenNames<'_>, report: &mut Report) -> io::Result<()> {
    let rows = complete::<tables::SubunitDesigns>(frame)?;
    if !report.refresh_is_current(TableId::SubunitDesigns, frame.hour) {
        report.limitation(replay_data::cadence::STAGGER_LIMITATION, TABLE);
        return Ok(());
    }
    let mut recorded = BTreeSet::<(Option<&[u8]>, &[u8])>::new();
    for row in rows {
        let Some(&name) = tokens.get(&row.token) else {
            report.difference(format!("sub-unit design {}:{}", row.scope, row.token), row.token, "unresolved in the recorded lexical dictionary");
            continue;
        };
        let scope = if row.scope == SubunitDesignRow::GLOBAL { None } else { Some(required_country_tag(row.scope, &countries.links)?) };
        recorded.insert((scope, name));
    }
    let mut compared = 0;
    for template in save.division_templates.values() {
        for unit in template.composition.values() {
            compared += 1;
            if !recorded.contains(&(Some(template.country.as_slice()), unit.as_slice())) && !recorded.contains(&(None, unit.as_slice())) {
                report.difference(
                    format!("division template {} of {} sub-unit {}", template.template, tag_text(Some(&template.country)), String::from_utf8_lossy(unit)),
                    "no recorded stat block",
                    "the country's own stat block or the global definition",
                );
            }
        }
    }
    report.compared(TABLE, compared);
    report.limitation("the save holds no sub-unit stats, so every saved template's sub-unit is checked for a recorded stat block of its country or the global definition, not for the stat values themselves", TABLE);
    Ok(())
}

#[cfg(test)]
mod tests;
