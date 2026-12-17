
use std::{collections::BTreeMap, io};

use content_reader_save::Save;
use replay_data::{rows::CountryRow, rows::tables};
use replay_frame::frame::DecodedFrame;

use super::{Report, complete, country_tag, invalid, tag_text};

pub fn compare(
    frame: &DecodedFrame,
    saved: &Save,
    links: &BTreeMap<u32, &CountryRow>,
    report: &mut Report,
) -> io::Result<()> {
    let mut ok = report.attempt("GameSpeed", |report| compare_speed(frame, saved, report));
    ok &= report.attempt("ThreatSources", |report| {
        compare_sources(frame, saved, links, report)
    });
    ok &= report.attempt("WorldTension", |report| {
        compare_tension(frame, saved, report)
    });
    ok &= report.attempt("ThreatCountryAggregates", |report| {
        compare_aggregates(frame, report)
    });
    if ok {
        Ok(())
    } else {
        Err(invalid("one or more session comparisons failed"))
    }
}

fn compare_speed(frame: &DecodedFrame, saved: &Save, report: &mut Report) -> io::Result<()> {
    let [clock] = complete::<tables::Clock>(frame)? else {
        return Err(invalid("clock table must contain one clock"));
    };
    match saved.session.speed {
        Some(speed) => {
            if clock.speed != speed {
                report.difference("clock.speed", clock.speed, speed);
            }
            report.compared("GameSpeed", 1);
        }
        None => report.difference("clock.speed", clock.speed, "missing serialized speed"),
    }
    report.limitation(
        "speed is a live setting the player can change between the recorded callback and the save; setter runs on the main thread outside the hourly tick and clamps to 0..=4",
        "Clock.speed",
    );
    Ok(())
}

fn compare_sources(
    frame: &DecodedFrame,
    saved: &Save,
    links: &BTreeMap<u32, &CountryRow>,
    report: &mut Report,
) -> io::Result<()> {
    let recorded = complete::<tables::ThreatSources>(frame)?;
    for (position, row) in recorded.iter().enumerate() {
        if row.ordinal as usize != position {
            return Err(invalid(
                "captured threat sources are not a dense ordinal sequence",
            ));
        }
    }
    let Some(expected) = &saved.session.threat_sources else {
        report.difference(
            "threat.sources",
            format!("{} decoded native rows", recorded.len()),
            "missing serialized threat block",
        );
        return Ok(());
    };
    if recorded.len() != expected.len() {
        report.difference("threat.source_count", recorded.len(), expected.len());
    }
    let mut compared = 0;
    for (actual, expected) in recorded.iter().zip(expected) {
        let label = format!("threat source {}", expected.ordinal);
        if !expected.extra_keys.is_empty() {
            report.difference(
                format!("{label}.unmodelled_keys"),
                "none",
                expected
                    .extra_keys
                    .iter()
                    .map(|key| String::from_utf8_lossy(key).into_owned())
                    .collect::<Vec<_>>()
                    .join(","),
            );
        }
        compared += 1;
        for (field, captured, saved) in [
            ("threat", actual.current_raw, expected.threat.raw),
            ("final_threat", actual.final_raw, expected.final_threat.raw),
            ("daily", actual.daily_raw, expected.daily.raw),
        ] {
            if captured != saved {
                report.difference(format!("{label}.{field}"), captured, saved);
            }
        }
        for (field, reference, expected) in [
            ("tag", actual.country, expected.tag.as_deref()),
            ("target", actual.second_country, expected.target.as_deref()),
        ] {
            let actual = if reference as i32 > 0 {
                country_tag(reference, links)?
            } else {
                None
            };
            if actual != expected {
                report.difference(
                    format!("{label}.{field}"),
                    tag_text(actual),
                    tag_text(expected),
                );
            }
        }
        let date = expected.date.engine_hour()?;
        if actual.date != date {
            report.difference(format!("{label}.date"), actual.date, date);
        }
        match &expected.label {
            Some(text) if &actual.reason != text => report.difference(
                format!("{label}.label"),
                String::from_utf8_lossy(&actual.reason).into_owned(),
                String::from_utf8_lossy(text).into_owned(),
            ),
            Some(_) => {}
            None => report.difference(
                format!("{label}.label"),
                String::from_utf8_lossy(&actual.reason).into_owned(),
                "missing serialized label",
            ),
        }
    }
    report.compared("ThreatSources", compared);
    report.limitation(
        "serialized tag and target compare resolved country identity and cannot certify equivalent raw country-link aliases; the writer emits both tags and omits a reference that is not positive",
        "ThreatSources.country, ThreatSources.second_country",
    );
    Ok(())
}

fn compare_tension(frame: &DecodedFrame, saved: &Save, report: &mut Report) -> io::Result<()> {
    let [tension] = complete::<tables::WorldTension>(frame)? else {
        return Err(invalid("world tension table must contain one row"));
    };
    if let Some(expected) = &saved.session.threat_sources {
        let sources = i32::try_from(expected.len())
            .map_err(|_| invalid("saved threat source count exceeds i32"))?;
        if tension.source_count != sources {
            report.difference("world_tension.source_count", tension.source_count, sources);
        }
        report.compared("WorldTension", 1);
    }
    report.limitation(
        "the world-threat writer saves only its source vector: the resident total and aggregate count are rebuilt on load by the game and have no saved counterpart. The total is clamp(sum of source contributions, 0, 10000000)/100 as of the last update, not a serialized value",
        "WorldTension.total_raw, WorldTension.country_aggregate_count",
    );
    Ok(())
}

fn compare_aggregates(frame: &DecodedFrame, report: &mut Report) -> io::Result<()> {
    let recorded = complete::<tables::ThreatCountryAggregates>(frame)?;
    for (slot, row) in recorded.iter().enumerate() {
        if row.country_slot as usize != slot {
            return Err(invalid(
                "captured threat aggregates are not a dense slot sequence",
            ));
        }
    }
    report.limitation(
        "the per-country threat cache is rebuilt by the game and is never serialized; its slots are compared against no save value",
        format!(
            "ThreatCountryAggregates: {} decoded rows, zero save comparisons",
            recorded.len()
        ),
    );
    Ok(())
}
