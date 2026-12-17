use std::io;

use replay_data::rows::StateMovementTerms;
use replay_data::rows::TableId;
use replay_data::rows::tables;
use replay_frame::frame::DecodedFrame;

use super::{Report, invalid};

pub fn compare(frame: &DecodedFrame, report: &mut Report) {
    report.attempt_table(TableId::MovementStateTerms, |r| {
        r.compared("MovementStateTerms", state_terms(frame)?);
        r.limitation(
            "Movement state terms are the location state's country modifier block entries (army speed, attack speed, controller and enemy army speed) and the owner's movement relation to the state's controller, runtime accumulator values and predicates the save omits; compare them against paused memory at the sampled hour",
            "MovementStateTerms runtime entries",
        );
        Ok(())
    });
    report.attempt_table(TableId::CoreSupplyAccess, |r| {
        let rows = frame.complete::<tables::CoreSupplyAccess>()?;
        in_key_order(
            "CoreSupplyAccess",
            rows.iter().map(|row| (row.owner, row.province)),
        )?;
        if rows.iter().any(|row| row.access.is_none()) {
            return Err(invalid("CoreSupplyAccess contains a guarded read refusal"));
        }
        r.compared("CoreSupplyAccess", rows.len());
        r.limitation(
            "Core supply access is the runtime predicate over the owner's supply access in the location's controller area, which the save omits; compare it against paused memory at the sampled hour",
            "CoreSupplyAccess runtime access",
        );
        Ok(())
    });
    report.attempt_table(TableId::CountryUnitSpeedEntries, |r| {
        let rows = frame.complete::<tables::CountryUnitSpeedEntries>()?;
        in_key_order(
            "CountryUnitSpeedEntries",
            rows.iter().map(|row| (row.country, row.key)),
        )?;
        if rows.iter().any(|row| row.entry.is_none()) {
            return Err(invalid("CountryUnitSpeedEntries contains a guarded read refusal"));
        }
        r.compared("CountryUnitSpeedEntries", rows.len());
        r.limitation(
            "Country unit speed entries are runtime country modifier accumulator entries for the movement priority sub-unit's and its categories' keys, which the save omits; compare them against paused memory at the sampled hour",
            "CountryUnitSpeedEntries runtime entries",
        );
        Ok(())
    });
    report.attempt_table(TableId::RiverRelations, |r| {
        let rows = frame.complete::<tables::RiverRelations>()?;
        in_key_order(
            "RiverRelations",
            rows.iter().map(|row| (row.owner, row.controller)),
        )?;
        if rows.iter().any(|row| row.entry.is_none()) {
            return Err(invalid("RiverRelations contains a guarded read refusal"));
        }
        r.compared("RiverRelations", rows.len());
        r.limitation(
            "River relations are the runtime river_crossing_factor_against entries of the owner's diplomatic relations, whose modifier accumulators the save omits; compare them against paused memory at the sampled hour",
            "RiverRelations runtime entries",
        );
        Ok(())
    });
    report.attempt_table(TableId::DivisionTransportSpeeds, |r| {
        let rows = frame.complete::<tables::DivisionTransportSpeeds>()?;
        in_key_order(
            "DivisionTransportSpeeds",
            rows.iter().map(|row| (row.owner, row.region)),
        )?;
        if rows.iter().any(|row| row.speed.is_none()) {
            return Err(invalid("DivisionTransportSpeeds contains a guarded read refusal"));
        }
        r.compared("DivisionTransportSpeeds", rows.len());
        r.limitation(
            "Division transport speeds are runtime getter results (regional weather and every enemy navy's regional operands) the save omits; compare them against paused memory at the sampled hour",
            "DivisionTransportSpeeds runtime speeds",
        );
        Ok(())
    });
}

fn state_terms(frame: &DecodedFrame) -> io::Result<usize> {
    let rows = frame.complete::<tables::MovementStateTerms>()?;
    in_key_order(
        "MovementStateTerms",
        rows.iter().map(|row| (row.state, row.roster, row.owner)),
    )?;
    if rows.iter().any(|row| {
        row.terms.is_some_and(|terms| {
            terms.branch & StateMovementTerms::RELATION_MASK > StateMovementTerms::ENEMY
                || terms.branch
                    & !(StateMovementTerms::RELATION_MASK | StateMovementTerms::ATTACK_REFUSED)
                    != 0
        })
    }) {
        return Err(invalid(
            "MovementStateTerms holds a controller branch outside neither, friendly and enemy",
        ));
    }
    if rows.iter().any(|row| {
        row.terms
            .is_none_or(|terms| terms.branch & StateMovementTerms::ATTACK_REFUSED != 0)
    }) {
        return Err(invalid(
            "MovementStateTerms contains a guarded read refusal",
        ));
    }
    Ok(rows.len())
}

fn in_key_order<K: Ord>(table: &str, mut keys: impl Iterator<Item = K>) -> io::Result<()> {
    let Some(mut previous) = keys.next() else {
        return Ok(());
    };
    for key in keys {
        if previous >= key {
            return Err(invalid(format!("{table} rows are not in key order")));
        }
        previous = key;
    }
    Ok(())
}
