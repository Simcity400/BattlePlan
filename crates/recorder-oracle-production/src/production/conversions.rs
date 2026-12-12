use super::*;
use content_reader_key_names::equipment::Database;
use replay_data::rows::{OutputPurpose, ProductionLineConversionRow};

const TABLE: &str = "ProductionLineConversions";

pub fn compare_conversions(
    frame: &DecodedFrame,
    saved: &production::Pack,
    equipment: &Database,
    report: &mut Report,
) -> io::Result<()> {
    if !daily_read(frame, TableId::ProductionLineConversions) {
        return Ok(());
    }
    report.limitation(
        "the game orders a line's sources by can_convert_from position refined by module matching, which the save does not keep; each source read is checked for the game's eligibility, not its rank",
        TABLE,
    );
    let outputs: BTreeMap<(u64, u32), &replay_data::rows::ProductionLineOutputRow> =
        complete::<tables::ProductionLineOutput>(frame)?
            .iter()
            .map(|row| ((row.line, row.ordinal), row))
            .collect();
    let mut latest: BTreeMap<u64, (&ProductionLineConversionRow, bool)> = BTreeMap::new();
    for row in complete::<tables::ProductionLineConversions>(frame)? {
        let label = format!("production line conversion {}:{}", row.line, row.ordinal);
        match outputs.get(&(row.line, row.ordinal)) {
            Some(output) if output.purpose() == OutputPurpose::Converted => {}
            Some(output) => report.difference(format!("{label}.purpose"), output.purpose(), OutputPurpose::Converted),
            None => report.difference(label.clone(), "absent from ProductionLineOutput", "a converted output row"),
        }
        if row.latest_hour > frame.hour {
            report.difference(format!("{label}.latest_hour"), row.latest_hour, format!("at most {}", frame.hour));
        }
        latest
            .entry(row.line)
            .and_modify(|(held, tied)| match row.latest_hour.cmp(&held.latest_hour) {
                std::cmp::Ordering::Greater => (*held, *tied) = (row, false),
                std::cmp::Ordering::Equal => *tied = true,
                std::cmp::Ordering::Less => {}
            })
            .or_insert((row, false));
    }
    let countries = saved.countries.as_ref().ok_or_else(|| invalid("save lacks production country roster"))?;
    let mut lines = BTreeMap::new();
    for (tag, country) in report.canonical_countries(countries) {
        let production = country.production.as_ref().ok_or_else(|| invalid("saved country lacks serialized production"))?;
        for line in &production.lines {
            lines.insert(line.base.id, (tag.as_slice(), line));
        }
    }
    let variants = saved.variants.as_ref().ok_or_else(|| invalid("save lacks its equipment variants"))?;
    let (mut compared, mut tied, mut ended, mut family) = (0, 0, 0, 0);
    for (line, (row, tie)) in latest {
        if tie {
            tied += 1;
            continue;
        }
        let Some(&(tag, saved_line)) = lines.get(&line) else {
            ended += 1;
            continue;
        };
        let label = format!("production line conversion {line}:{}", row.ordinal);
        let source = match row.source() {
            Ok(Some(source)) => source,
            Ok(None) => continue,
            Err(why) => {
                report.difference(format!("{label}.source"), why, "a source the game converts from");
                continue;
            }
        };
        compared += 1;
        let Some(target) = variants.get(&saved_line.variant) else {
            report.difference(format!("{label}.target"), saved_line.variant, "absent from saved equipment");
            continue;
        };
        let Some(from) = variants.get(&source) else {
            report.difference(format!("{label}.source"), source, "absent from saved equipment");
            continue;
        };
        match eligible(target, from, variants, equipment) {
            Eligible::Yes => {}
            Eligible::Family => family += 1,
            Eligible::No => report.difference(
                format!("{label}.source"),
                String::from_utf8_lossy(&from.definition).into_owned(),
                format!("a design {} converts from", String::from_utf8_lossy(&target.definition)),
            ),
        }
        if from.obsolete != Some(true) && from.creator.as_deref() == Some(tag) {
            report.difference(format!("{label}.source"), "a current design of the converting country", "an obsolete or foreign design");
        }
    }
    if tied != 0 {
        report.limitation("two sources of one line were last read in the same hour, so which is current is not decided", format!("{TABLE}: {tied} lines"));
    }
    if ended != 0 {
        report.limitation("ended production lines are absent from the save, so their sources cannot be checked", format!("{TABLE}: {ended} lines"));
    }
    if family != 0 {
        report.limitation(
            "a source of the same design lineage as a root design is eligible only by the type's conversion-family flag, which is not recorded",
            format!("{TABLE}: {family} lines"),
        );
    }
    report.compared(TABLE, compared);
    Ok(())
}

enum Eligible {
    Yes,
    Family,
    No,
}

fn eligible(target: &production::Variant, from: &production::Variant, variants: &BTreeMap<u64, production::Variant>, equipment: &Database) -> Eligible {
    let listed = |name: &[u8]| equipment.named(name).is_some_and(|kind| kind.can_convert_from.iter().any(|from_type| from_type.eq_ignore_ascii_case(&from.definition)));
    let archetype = equipment.named(&target.definition).and_then(|kind| kind.archetype).map(|at| equipment.equipment[at].name.as_slice());
    if listed(&target.definition) || archetype.is_some_and(listed) {
        return Eligible::Yes;
    }
    let root = |variant: &production::Variant| {
        let mut root = variant.id;
        let mut parent = variant.design.parent;
        for _ in 0..=variants.len() {
            let Some(next) = parent.and_then(|parent| variants.get(&parent)) else { break };
            (root, parent) = (next.id, next.design.parent);
        }
        root
    };
    if target.id == from.id || root(target) != root(from) {
        return Eligible::No;
    }
    if target.design.parent.is_some() { Eligible::Yes } else { Eligible::Family }
}
