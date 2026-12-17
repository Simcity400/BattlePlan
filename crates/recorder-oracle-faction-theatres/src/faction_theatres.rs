
use std::{collections::BTreeMap, io};

use content_reader_save::Save;
use replay_data::{rows::FactionTheatreRow, rows::Recorded, rows::tables};
use replay_frame::frame::DecodedFrame;

use super::{CountryContext, Report, complete, invalid, required_country_tag};

pub fn compare(
    frame: &DecodedFrame,
    save: &Save,
    countries: &CountryContext<'_>,
    report: &mut Report,
) -> io::Result<()> {
    let mut captured: BTreeMap<u64, BTreeMap<u32, &FactionTheatreRow>> = BTreeMap::new();
    for row in complete::<tables::FactionTheatres>(frame)? {
        if row.faction == 0
            || captured
                .entry(row.faction)
                .or_default()
                .insert(row.ordinal, row)
                .is_some()
        {
            return Err(invalid(
                "FactionTheatres has a null faction or a duplicate ordinal",
            ));
        }
    }
    let label = |id: u64| format!("faction type={} id={}", id as u32, id >> 32);
    let mut compared = 0;
    for (&id, faction) in &save.factions {
        let mut rows = captured.remove(&id).unwrap_or_default();
        for (ordinal, expected) in faction.theatres.iter().enumerate() {
            let field = format!("{}.theatres[{ordinal}]", label(id));
            let key = u32::try_from(ordinal)
                .map_err(|_| invalid("saved faction theatres exceed u32 ordinals"))?;
            let Some(row) = rows.remove(&key) else {
                report.difference(&field, "absent", "present");
                continue;
            };
            compared += 1;
            let Some(icon) = &faction.icon else {
                return Err(invalid(
                    "saved faction with theatres lacks the icon its writer always emits",
                ));
            };
            check(report, &field, "icon", &row.icon, icon, |bytes| {
                String::from_utf8_lossy(bytes).into_owned()
            });
            check(
                report,
                &field,
                "regions",
                &row.regions,
                &expected.regions,
                |ids| format!("{ids:?}"),
            );
            let saved_count = u32::try_from(expected.countries.len())
                .map_err(|_| invalid("saved theatre country list exceeds u32"))?;
            check(
                report,
                &field,
                "country_count",
                &row.country_count,
                &saved_count,
                u32::to_string,
            );
            let tags = |links: &[u32]| {
                links
                    .iter()
                    .map(|&link| required_country_tag(link, &countries.links).map(<[u8]>::to_vec))
                    .collect::<io::Result<Vec<_>>>()
            };
            let tag_text = |tags: &Vec<Vec<u8>>| {
                let tags: Vec<_> = tags.iter().map(|t| String::from_utf8_lossy(t)).collect();
                format!("{tags:?}")
            };
            check(
                report,
                &field,
                "hidden_for",
                &tags(&row.hidden_for)?,
                &expected.hidden,
                tag_text,
            );
            let Some(saved_name) = &expected.name else {
                return Err(invalid(
                    "saved faction theatre lacks the name its text writer always emits",
                ));
            };
            match &row.name {
                Recorded::Value(name) => check(report, &field, "name", name, saved_name, |bytes| {
                    String::from_utf8_lossy(bytes).into_owned()
                }),
                Recorded::NotRecorded => not_recorded(report, &field, "name"),
            }
            match row.owner {
                Recorded::Value(owner) => {
                    let owner = Some(required_country_tag(owner, &countries.links)?.to_vec());
                    check(report, &field, "owner", &owner, &expected.tag, |tag| {
                        tag.as_deref()
                            .map_or("absent".into(), |t| String::from_utf8_lossy(t).into_owned())
                    });
                }
                Recorded::NotRecorded => not_recorded(report, &field, "owner"),
            }
            match row.commander {
                Recorded::Value(commander) => check(
                    report,
                    &field,
                    "commander",
                    &commander,
                    &expected.commander,
                    |handle| {
                        handle.map_or("none".into(), |handle| {
                            format!("type={} id={}", handle as u32, handle >> 32)
                        })
                    },
                ),
                Recorded::NotRecorded => not_recorded(report, &field, "commander"),
            }
            match &row.countries {
                Recorded::Value(links) => check(
                    report,
                    &field,
                    "countries",
                    &tags(links)?,
                    &expected.countries,
                    tag_text,
                ),
                Recorded::NotRecorded => not_recorded(report, &field, "countries"),
            }
        }
        for ordinal in rows.keys() {
            report.difference(
                format!("{}.theatres[{ordinal}]", label(id)),
                "present",
                "absent",
            );
        }
    }
    for (id, rows) in captured {
        for ordinal in rows.keys() {
            report.difference(
                format!("{}.theatres[{ordinal}] (faction not saved)", label(id)),
                "present",
                "absent",
            );
        }
    }
    report.compared("FactionTheatres", compared);
    report.limitation(
        "the theatre hidden-pin set saves as token 0x2C8C, read as `hidden` (the spelling of that token for the event, idea-category and achievement readers); no inspected save had a nonempty set",
        "FactionTheatres.hidden_for",
    );
    Ok(())
}

fn not_recorded(report: &mut Report, theatre: &str, field: &str) {
    report.limitation(&format!("FactionTheatres.{field} not recorded"), theatre);
}

fn check<T: PartialEq + ?Sized>(
    report: &mut Report,
    theatre: &str,
    field: &str,
    captured: &T,
    saved: &T,
    text: impl Fn(&T) -> String,
) {
    report.scalar_checks += 1;
    if captured != saved {
        report.difference(format!("{theatre}.{field}"), text(captured), text(saved));
    }
}
