use super::*;
use replay_data::{rows::Recorded, rows::UnitCombatReferences};

pub fn compare(frame: &DecodedFrame, report: &mut Report) {
    report.attempt("DivisionMovement combat-reference consistency", |report| {
        for row in frame.complete::<tables::DivisionMovement>()? {
            check_packet(
                frame,
                report,
                &row.combat_references,
                row.combat_count,
                "DivisionMovement.combat_references",
                row.division,
            )?;
        }
        Ok(())
    });
    report.attempt(
        "RailwayGunCounterInputs combat-reference consistency",
        |report| {
            for row in frame.complete::<tables::RailwayGunCounterInputs>()? {
                check_packet(
                    frame,
                    report,
                    &row.combat_references,
                    row.combat_count,
                    "RailwayGunCounterInputs.combat_references",
                    row.gun,
                )?;
            }
            Ok(())
        },
    );
}
fn check_packet(
    frame: &DecodedFrame,
    report: &mut Report,
    field: &Recorded<Option<UnitCombatReferences>>,
    count: u32,
    name: &str,
    unit: u64,
) -> io::Result<()> {
    let label = format!("{name} {unit:#x}");
    let Some(packet) = report.recorded(field, name, &label) else {
        return Ok(());
    };
    let Some(packet) = packet else {
        report.difference(
            &label,
            "unavailable",
            "required same-hour complete native unit vector",
        );
        return Ok(());
    };
    if !packet.valid_at(frame.hour, count) {
        report.difference(
            &label,
            "stale, malformed or different count",
            "current-hour exact count and supported authenticated kinds",
        );
        return Ok(());
    }
    for (ordinal, entry) in packet.entries.iter().enumerate() {
        let present = match entry.kind {
            0 | 1 => frame
                .complete::<tables::LandCombats>()?
                .binary_search_by_key(&entry.combat, |row| row.id)
                .is_ok(),
            2 => frame
                .complete::<tables::NavalCombats>()?
                .binary_search_by_key(&entry.combat, |row| row.id)
                .is_ok(),
            _ => false,
        };
        let entry_label = format!("{label}[{ordinal}] {:#x}", entry.combat);
        if !present {
            report.difference(&entry_label, "absent from recorded class census", "present");
            continue;
        }
        if entry.kind <= 1 {
            let rows = frame.complete::<tables::LandCombatDetails>()?;
            let Ok(at) = rows.binary_search_by_key(&entry.combat, |row| row.combat) else {
                report.difference(
                    &entry_label,
                    "absent from recorded land class operands",
                    "present",
                );
                continue;
            };
            if let Some(border) = report.recorded(
                &rows[at].border_war,
                "LandCombatDetails.border_war",
                &entry_label,
            ) {
                let actual_kind = u8::from(border.is_some());
                if entry.kind != actual_kind {
                    report.difference(format!("{entry_label}.kind"), entry.kind, actual_kind);
                }
            }
        }
    }
    report.limitation("the unit save writer does not save its combat vector. Order, repeats, kind and handle association are checked only within the recording; saved combat-side participants are a separate comparison and cannot certify this unit-owned vector. A matched-hour independent native witness remains required. The railway gun's saved combat list is a different vector",&label);
    Ok(())
}
