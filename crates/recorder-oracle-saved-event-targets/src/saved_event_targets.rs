use super::{Report, complete, counters::eq, country_tag};
use content_reader_save::saved_event_targets::Target;
use replay_data::{rows::CountryRow, rows::GlobalSavedEventTargetRow, rows::tables};
use replay_frame::frame::DecodedFrame;
use std::{collections::BTreeMap, io};
pub fn compare(
    frame: &DecodedFrame,
    saved: &[Target],
    links: &BTreeMap<u32, &CountryRow>,
    report: &mut Report,
) -> io::Result<()> {
    compare_rows(
        complete::<tables::GlobalSavedEventTargets>(frame)?,
        saved,
        links,
        report,
    )
}
fn compare_rows(
    rows: &[GlobalSavedEventTargetRow],
    saved: &[Target],
    links: &BTreeMap<u32, &CountryRow>,
    report: &mut Report,
) -> io::Result<()> {
    eq(report, "saved_event_target.count", rows.len(), saved.len());
    for (r, s) in rows.iter().zip(saved) {
        let country = if r.country > 0 {
            country_tag(r.country as u32, links)?.map(<[u8]>::to_vec)
        } else {
            None
        };
        let label = format!("saved_event_target[{}]", r.ordinal);
        let name = if r.live & GlobalSavedEventTargetRow::UNSAVED_NAME != 0 {
            b"".as_slice()
        } else {
            &r.name
        };
        eq(
            report,
            &format!("{label}.name"),
            name.escape_ascii().to_string(),
            s.name.escape_ascii().to_string(),
        );
        eq(report, &format!("{label}.state"), r.state, s.state);
        eq(
            report,
            &format!("{label}.country"),
            country.map(|s| s.escape_ascii().to_string()),
            s.country.as_ref().map(|s| s.escape_ascii().to_string()),
        );
        eq(
            report,
            &format!("{label}.character"),
            r.character,
            s.character,
        );
        for (mask, kind) in GlobalSavedEventTargetRow::KINDS {
            if mask == GlobalSavedEventTargetRow::COMBATANT {
                continue;
            }
            if r.live & mask != 0 || mask == GlobalSavedEventTargetRow::REGION {
                eq(
                    report,
                    &format!("{label}.{kind}.present"),
                    r.live & mask != 0,
                    s.present & mask != 0,
                );
            }
        }
        eq(
            report,
            &format!("{label}.unknown_fields"),
            Vec::<String>::new(),
            s.extra_keys
                .iter()
                .map(|s| s.escape_ascii().to_string())
                .collect::<Vec<_>>(),
        );
    }
    report.compared("GlobalSavedEventTargets", rows.len().min(saved.len()));
    report.limitation("raw reference identities and strategic-region IDs are not recorded; live kinds compare by saved key presence. Dead or scalar-shadowed references may still be saved", "GlobalSavedEventTargets.live");
    report.limitation(
        "reference liveness and character-to-leader are runtime lookups, not saved fields",
        "GlobalSavedEventTargets.live/character_leader",
    );
    report.limitation("non-positive country words are not serialized; aliases compare through CountryLinks to the emitted tag", "GlobalSavedEventTargets.country");
    report.limitation(
        "combatant pointer is asserted unpersistable and emits no field",
        "GlobalSavedEventTargets.live.combatant",
    );
    Ok(())
}
