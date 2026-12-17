use super::*;
use content_reader_parser::parser::{Item, Value};

fn equal<T: std::fmt::Debug + PartialEq>(
    report: &mut Report,
    label: impl AsRef<str>,
    actual: T,
    expected: T,
) {
    if actual != expected {
        report.difference(label, actual, expected);
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct History {
    hour: i32,
    province: u32,
    attacker: Vec<u8>,
    defender: Vec<u8>,
    kind: i32,
}
#[derive(Default)]
struct Division {
    manpower: Vec<(Vec<u8>, i32)>,
}
#[derive(Default)]
pub struct Saved {
    history: Vec<History>,
    divisions: BTreeMap<u64, Division>,
    losses: BTreeMap<u64, [replay_data::rows::LandSideLosses; 2]>,
    allow_zero: BTreeMap<u64, [Option<bool>; 2]>,
}
fn field<'a>(items: &'a [Item], key: &[u8]) -> io::Result<Option<&'a Value>> {
    let mut found = items.iter().filter(|i| i.key.as_deref() == Some(key));
    let result = found.next().map(|i| &i.value);
    if found.next().is_some() {
        return Err(invalid(format!(
            "duplicate land save field {}",
            String::from_utf8_lossy(key)
        )));
    }
    Ok(result)
}
fn required<'a>(items: &'a [Item], key: &[u8]) -> io::Result<&'a Value> {
    field(items, key)?.ok_or_else(|| {
        invalid(format!(
            "missing land save field {}",
            String::from_utf8_lossy(key)
        ))
    })
}
fn block(v: &Value) -> io::Result<&[Item]> {
    v.items().ok_or_else(|| invalid("land save block expected"))
}
fn scalar(v: &Value) -> io::Result<&[u8]> {
    v.scalar()
        .ok_or_else(|| invalid("land save scalar expected"))
}
fn number<T: std::str::FromStr>(v: &Value) -> io::Result<T> {
    std::str::from_utf8(scalar(v)?)
        .ok()
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| invalid("land save integer invalid"))
}
fn handle(v: &Value) -> io::Result<u64> {
    let i = block(v)?;
    let id: u32 = number(required(i, b"id")?)?;
    let kind: u32 = number(required(i, b"type")?)?;
    Ok(u64::from(id) << 32 | u64::from(kind))
}
fn division_handle(items: &[Item]) -> io::Result<u64> {
    let mut copies = items.iter().filter(|i| i.key.as_deref() == Some(b"id"));
    let first = handle(
        &copies
            .next()
            .ok_or_else(|| invalid("missing land save division id"))?
            .value,
    )?;
    for copy in copies {
        if handle(&copy.value)? != first {
            return Err(invalid("land save division id copies differ"));
        }
    }
    Ok(first)
}

fn saved_losses(side: &[Item]) -> io::Result<(replay_data::rows::LandSideLosses, Option<bool>)> {
    let log = block(required(side, b"log")?)?;
    let stats = block(required(log, b"combat_side_data")?)?;
    let manpower = field(stats, b"manpower_lost")?
        .map(number::<i32>)
        .transpose()?
        .unwrap_or(0);
    if manpower < 0 {
        return Err(invalid("saved manpower loss is not positive"));
    }
    let mut equipment = Vec::new();
    let mut allow_zero = None;
    if let Some(pool) = field(stats, b"equipment_lost")? {
        let pool = block(pool)?;
        allow_zero = Some(match scalar(required(pool, b"allow_zero_entries")?)? {
            b"yes" => true,
            b"no" => false,
            _ => return Err(invalid("invalid loss pool allow_zero_entries")),
        });
        for entry in pool
            .iter()
            .filter(|i| i.key.as_deref() == Some(b"equipment"))
        {
            let entry = block(&entry.value)?;
            equipment.push(replay_data::rows::LandEquipmentLoss {
                variant: handle(required(entry, b"id")?)?,
                amount_raw: Decimal::parse(scalar(required(entry, b"amount")?)?)?.raw,
            });
        }
    }
    Ok((
        replay_data::rows::LandSideLosses {
            manpower,
            equipment,
        },
        allow_zero,
    ))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Comparison {
    Divisions,
    Losses,
    History,
}
pub fn read(items: &[Item], comparison: Comparison) -> io::Result<Saved> {
    let mut out = Saved::default();
    if comparison != Comparison::Divisions {
        let combats = block(required(items, b"combat")?)?;
        if comparison != Comparison::History {
            for entry in combats.iter().filter(|i| {
                matches!(
                    i.key.as_deref(),
                    Some(b"land_combat" | b"border_war_combat")
                )
            }) {
                let fields = block(&entry.value)?;
                let id = handle(required(fields, b"id")?)?;
                let attacker = saved_losses(block(required(fields, b"attacker")?)?)?;
                let defender = saved_losses(block(required(fields, b"defender")?)?)?;
                if out.losses.insert(id, [attacker.0, defender.0]).is_some() {
                    return Err(invalid("duplicate saved combat losses"));
                }
                out.allow_zero.insert(id, [attacker.1, defender.1]);
            }
        }
        if comparison != Comparison::Losses
            && let Some(history) = field(combats, b"history")?
            && let Some(entries) = field(block(history)?, b"history")?
        {
            for entry in block(entries)? {
                if entry.key.is_some() {
                    return Err(invalid("keyed combat history entry"));
                }
                let i = block(&entry.value)?;
                out.history.push(History {
                    hour: save::GameDate::parse(scalar(required(i, b"end_date")?)?)?
                        .engine_hour()?,
                    province: number(required(i, b"location")?)?,
                    attacker: scalar(required(i, b"attacker")?)?.to_vec(),
                    defender: scalar(required(i, b"defender")?)?.to_vec(),
                    kind: number(required(i, b"type")?)?,
                });
            }
        }
    }
    if comparison != Comparison::Losses
        && comparison != Comparison::History
        && let Some(countries) = field(items, b"countries")?
    {
        read_division_countries(block(countries)?.iter(), &mut out)?;
    }
    Ok(out)
}

pub fn read_projected_divisions(
    document: &save::SaveDocument,
    frame: &DecodedFrame,
) -> io::Result<Saved> {
    let countries = country_items(document, frame)?;
    let mut out = Saved::default();
    read_division_countries(countries.into_iter(), &mut out)?;
    Ok(out)
}

fn read_division_countries<'a>(
    countries: impl Iterator<Item = &'a Item>,
    out: &mut Saved,
) -> io::Result<()> {
    for country in countries {
        if let Some(units) = field(block(&country.value)?, b"units")? {
            for army in block(units)?
                .iter()
                .filter(|i| i.key.as_deref() == Some(b"division"))
            {
                let i = block(&army.value)?;
                let id = division_handle(i)?;
                let mut division = Division::default();
                let manpower = block(required(i, b"army_manpower")?)?;
                let values = block(required(manpower, b"army_manpower_value")?)?;
                for v in values.iter().filter(|i| i.key.as_deref() == Some(b"value")) {
                    let v = block(&v.value)?;
                    division.manpower.push((
                        scalar(required(v, b"tag")?)?.to_vec(),
                        number(required(v, b"value")?)?,
                    ));
                }
                if out.divisions.insert(id, division).is_some() {
                    return Err(invalid("duplicate land save division"));
                }
            }
        }
    }
    Ok(())
}

pub fn compare_losses(frame: &DecodedFrame, saved: &Saved, report: &mut Report) -> io::Result<()> {
    let rows = frame.complete::<tables::LandCombatProgress>()?;
    let mut seen = BTreeSet::new();
    for row in rows {
        if !seen.insert(row.combat) {
            return Err(invalid("duplicate hourly combat losses"));
        }
        let Some(expected) = saved.losses.get(&row.combat) else {
            report.difference(
                format!("LandCombatProgress losses {}", row.combat),
                "present",
                "absent",
            );
            continue;
        };
        let manpower = [
            report.recorded(
                &row.attacker_manpower_loss,
                "LandCombatProgress.attacker_manpower_loss",
                row.combat.to_string(),
            ),
            report.recorded(
                &row.defender_manpower_loss,
                "LandCombatProgress.defender_manpower_loss",
                row.combat.to_string(),
            ),
        ];
        let pools = [
            report.recorded(
                &row.attacker_equipment_losses,
                "LandCombatProgress.attacker_equipment_losses",
                row.combat.to_string(),
            ),
            report.recorded(
                &row.defender_equipment_losses,
                "LandCombatProgress.defender_equipment_losses",
                row.combat.to_string(),
            ),
        ];
        for side in 0..2 {
            if let Some(&manpower) = manpower[side] {
                equal(
                    report,
                    format!("combat {} side {side} manpower_lost", row.combat),
                    manpower.max(0),
                    expected[side].manpower,
                );
                if manpower < 0 {
                    report.limitation("the game omits nonpositive manpower; the save cannot certify its negative magnitude", format!("combat {} side {side}", row.combat));
                }
            }
            if let Some(pool) = pools[side] {
                if let Some(allow_zero) = saved.allow_zero[&row.combat][side] {
                    let projected = pool
                        .iter()
                        .filter(|e| allow_zero || e.amount_raw != 0)
                        .cloned()
                        .collect::<Vec<_>>();
                    equal(
                        report,
                        format!("combat {} side {side} equipment_lost", row.combat),
                        &projected,
                        &expected[side].equipment,
                    );
                } else {
                    report.limitation("the game gates equipment_lost on archetype allocations, not variant entries; an omitted wrapper cannot certify an empty variant pool", format!("combat {} side {side}", row.combat));
                }
            }
        }
    }
    for id in saved.losses.keys().filter(|id| !seen.contains(id)) {
        report.difference(
            format!("LandCombatProgress losses {id}"),
            "absent",
            "present",
        );
    }
    report.compared("LandCombatProgress casualties", rows.len());
    report.limitation("the game certifies counters of combats live at the save hour through LandCombatProgress; ended history omits casualty pools, so a later save cannot certify LandCombatResults terminal amounts or flush/deletion coverage", "terminal losses require matched final combat-window evidence and hook tests");
    Ok(())
}

pub fn compare_divisions(
    frame: &DecodedFrame,
    saved: &Saved,
    report: &mut Report,
) -> io::Result<()> {
    let countries = country_context(frame)?;
    let rows = frame.complete::<tables::DivisionLandInputs>()?;
    let mut seen = BTreeSet::new();
    for row in rows {
        if !seen.insert(row.division) {
            return Err(invalid("duplicate DivisionLandInputs"));
        }
        let Some(expected) = saved.divisions.get(&row.division) else {
            report.difference(
                format!("DivisionLandInputs {}", row.division),
                "present",
                "absent",
            );
            continue;
        };
        let mut manpower = Vec::new();
        for entry in &row.manpower {
            if entry.amount > 0 {
                let tag = if entry.country == 0 {
                    None
                } else {
                    let country = countries
                        .links
                        .get(&entry.country)
                        .ok_or_else(|| invalid("unknown division manpower country reference"))?;
                    (country.id == entry.country).then(|| country.tag.clone())
                };
                if tag.is_none() {
                    report.limitation(
                        "the game saves the raw tag string; an alias/null contributor's spelling is not captured by Countries or CountryLinks. Amount and position are still compared",
                        format!("division {} positive contributor {} raw country {}", row.division, manpower.len(), entry.country),
                    );
                }
                manpower.push((tag, entry.amount));
            }
        }
        let saved_manpower = expected
            .manpower
            .iter()
            .enumerate()
            .map(|(n, (tag, amount))| {
                let tag = if manpower.get(n).is_some_and(|(tag, _)| tag.is_none()) {
                    None
                } else {
                    Some(tag.clone())
                };
                (tag, *amount)
            })
            .collect::<Vec<_>>();
        equal(
            report,
            format!("division {} manpower", row.division),
            &manpower,
            &saved_manpower,
        );
    }
    equal(
        report,
        "DivisionLandInputs census",
        seen,
        saved.divisions.keys().copied().collect::<BTreeSet<_>>(),
    );
    report.compared("DivisionLandInputs", rows.len());
    report.limitation("the manpower writer omits nonpositive contributors; their values and positions cannot be certified","DivisionLandInputs.manpower");
    report.limitation("The unit writer does not serialize naval-transfer membership; that hourly operand is unverified","DivisionLandInputs.naval_transfer");
    Ok(())
}

fn multiset(values: impl IntoIterator<Item = History>) -> BTreeMap<History, usize> {
    let mut out = BTreeMap::new();
    for v in values {
        *out.entry(v).or_default() += 1;
    }
    out
}
fn retained_span_count(spans: &[(i32, i32)], manager_hour: i32) -> usize {
    let oldest =
        i64::from(manager_hour) - i64::from(engine_land_inputs::ccombat_history::RETENTION_HOURS);
    spans
        .iter()
        .filter(|&&(from, to)| {
            i64::from(to) >= oldest && from < manager_hour
        })
        .count()
}
fn compare_certified_history(
    captured: Vec<History>,
    spans: &[(i32, i32)],
    saved: &[History],
    manager_hour: i32,
    report: &mut Report,
) -> io::Result<usize> {
    if spans.iter().any(|&(from, to)| from >= to) || spans.windows(2).any(|w| w[0].1 > w[1].0) {
        return Err(invalid("land event coverage overlaps or is invalid"));
    }
    if captured.iter().any(|e| {
        !spans
            .iter()
            .any(|&(from, to)| e.hour >= from && e.hour <= to)
    }) {
        return Err(invalid("land event outside certified history span"));
    }
    let steps = |a: i32, b: i32| spans.iter().any(|&(from, to)| from <= a && b <= to);
    let certified = |hour: i32| {
        steps(hour.saturating_sub(1), hour)
            && (hour == manager_hour || steps(hour, hour.saturating_add(1)))
    };
    let oldest =
        i64::from(manager_hour) - i64::from(engine_land_inputs::ccombat_history::RETENTION_HOURS);
    let retained = |e: &History| i64::from(e.hour) >= oldest;
    let outside = captured.iter().filter(|e| !retained(e)).count();
    if outside != 0 {
        report.limitation(
            "combat history retention: the game prunes results older than H_u - 168 (engine literal 0xA8); the save cannot certify these recorded results",
            format!("{outside} results before hour {oldest}; last manager update H_u={manager_hour}"),
        );
    }
    if captured.iter().any(|e| e.hour > manager_hour) {
        return Err(invalid("land result after last manager update"));
    }
    let saved = multiset(
        saved
            .iter()
            .filter(|e| e.kind == 1 && retained(e) && e.hour <= manager_hour)
            .cloned(),
    );
    let recorded = multiset(captured.into_iter().filter(retained));
    let count = recorded.values().sum();
    let whole = |map: &BTreeMap<History, usize>| {
        map.iter()
            .filter(|(e, _)| certified(e.hour))
            .map(|(e, n)| (e.clone(), *n))
            .collect::<BTreeMap<_, _>>()
    };
    equal(
        report,
        "LandCombatResults saved history multiset",
        whole(&recorded),
        whole(&saved),
    );
    for (e, &n) in recorded.iter().filter(|(e, _)| !certified(e.hour)) {
        let held = saved.get(e).copied().unwrap_or(0);
        if held < n {
            report.difference(
                format!(
                    "LandCombatResults recorded result missing from the saved history at hour {}",
                    e.hour
                ),
                n,
                held,
            );
        }
    }
    let mut unseen = 0;
    for (e, &n) in saved.iter().filter(|(e, _)| !certified(e.hour)) {
        unseen += n.saturating_sub(recorded.get(e).copied().unwrap_or(0));
    }
    if unseen != 0 {
        report.limitation(
            "a land result stamped with an hour whose drains are not complete on both sides of its read is only partly observed: every recorded one must be in the save, but a saved one there may never have been observed",
            format!("{unseen} saved results"),
        );
    }
    Ok(count)
}
pub fn compare_events(
    replay: &Recording,
    frame: &DecodedFrame,
    saved: &Saved,
    report: &mut Report,
) -> io::Result<()> {
    const SELECTED: [TableId; 3] = [
        TableId::LandCombatResults,
        TableId::DestroyedDivisions,
        TableId::LandEventCoverage,
    ];
    let mut captured = Vec::new();
    let mut spans = Vec::new();
    let mut destroyed = 0;
    let mut blocks = replay
        .index
        .iter()
        .filter(|b| b.branch == frame.branch && b.first_hour <= frame.hour)
        .collect::<Vec<_>>();
    blocks.sort_by_key(|b| b.first_hour);
    for b in blocks {
        replay.visit(
            &[&b],
            &SELECTED,
            |_, hour_frame| {
            if hour_frame.hour > frame.hour {
                return Ok(false);
            }
            let decoded = Ok::<&replay_frame::frame::DecodedFrame, std::io::Error>(hour_frame)?;
            let coverage = decoded.complete::<tables::LandEventCoverage>()?;
            let [c] = coverage else {
                return Err(invalid("land event coverage must have one row"));
            };
            if !c.complete {
                report.limitation("land events before attachment, across loads/gaps/recovery or failed observation are unknown",format!("hours {}..{} epoch {}",c.from_hour,c.to_hour,c.epoch));
                return Ok(true);
            }
            if c.to_hour != decoded.hour || c.from_hour >= c.to_hour {
                return Err(invalid("land event coverage bounds invalid"));
            }
            spans.push((c.from_hour, c.to_hour));
            for result in decoded.complete::<tables::LandCombatResults>()? {
                if result.end_hour < c.from_hour || result.end_hour > c.to_hour {
                    return Err(invalid("land event outside its observed interval"));
                }
                captured.push(History {
                    hour: result.end_hour,
                    province: result.province,
                    attacker: result.history_tags[0].clone(),
                    defender: result.history_tags[1].clone(),
                    kind: 1,
                });
            }
            destroyed += decoded.complete::<tables::DestroyedDivisions>()?.len();
                Ok(true)
            },
            || Ok(()),
        )?;
    }
    let compared = compare_certified_history(captured, &spans, &saved.history, frame.hour, report)?;
    for w in spans.windows(2).filter(|w| w[0].1 < w[1].0) {
        report.limitation(
            "no certified land event observations across this recording gap",
            format!("hours {}..{}", w[0].1, w[1].0),
        );
    }
    report.compared("LandCombatResults", compared);
    report.compared("LandEventCoverage", retained_span_count(&spans, frame.hour));
    report.limitation("The combat-history writer saves location, attacker, defender, end_date and type, but no winner, commander, full country sets, start date, duration or raw outcome inputs","LandCombatResults");
    report.limitation("the game writes UNIT_KILL_HISTORY on the dying army, gated by unit-death processing; it deletes that army. No corresponding surviving killer-unit entry is proved; this event has no certified save comparator",format!("DestroyedDivisions: {destroyed} observed events, unverified"));
    Ok(())
}

pub fn compare_damage(replay: &Recording, frame: &DecodedFrame, report: &mut Report) -> io::Result<()> {
    const SELECTED: [TableId; 5] = [
        TableId::LandDivisionDamage,
        TableId::LandCombatResultObservers,
        TableId::LandCombatEdges,
        TableId::DestroyedDivisions,
        TableId::LandEventCoverage,
    ];
    let mut recorded = Recorded::default();
    let mut blocks = replay
        .index
        .iter()
        .filter(|b| b.branch == frame.branch && b.first_hour <= frame.hour)
        .collect::<Vec<_>>();
    blocks.sort_by_key(|b| b.first_hour);
    for b in blocks {
        replay.visit(
            &[&b],
            &SELECTED,
            |_, decoded| {
                if decoded.hour > frame.hour {
                    return Ok(false);
                }
                let [coverage] = decoded.complete::<tables::LandEventCoverage>()? else {
                    return Err(invalid("land event coverage must have one row"));
                };
                let read = (
                    decoded.complete::<tables::LandDivisionDamage>(),
                    decoded.complete::<tables::LandCombatResultObservers>(),
                    decoded.complete::<tables::LandCombatEdges>(),
                    decoded.complete::<tables::DestroyedDivisions>(),
                );
                match read {
                    (Ok(damage), Ok(observers), Ok(edges), Ok(destroyed)) if coverage.complete => {
                        recorded.damage.extend_from_slice(damage);
                        recorded.observers.extend_from_slice(observers);
                        for edge in edges {
                            if edge.kind == replay_data::rows::LandCombatEdgesRow::OPENED {
                                if *recorded.opened.entry(edge.combat).or_insert(decoded.hour) != decoded.hour {
                                    recorded.reused.insert(edge.combat);
                                }
                            } else if let Some(division) = edge.division {
                                recorded.exits.insert(edge.id, (division, edge.pending_strength_raw));
                            }
                        }
                        for row in destroyed.iter().filter(|row| row.triggering_combat.is_some()) {
                            recorded.wiped.extend(row.combats.iter().chain(row.triggering_combat.as_ref()).map(|&combat| (combat, row.division)));
                        }
                        for observer in observers {
                            if recorded.ended.insert(observer.combat, decoded.hour).is_some_and(|hour| hour != decoded.hour) {
                                recorded.reused.insert(observer.combat);
                            }
                        }
                    }
                    (damage, ..) => {
                        recorded.unrecorded.insert(decoded.hour);
                        if let Err(error) = damage {
                            report.limitation("division damage was not recorded for this hour", format!("hour {}: {error}", decoded.hour));
                        }
                    }
                }
                Ok(true)
            },
            || Ok(()),
        )?;
    }
    check_damage(&recorded, report);
    Ok(())
}

#[derive(Default)]
struct Recorded {
    damage: Vec<replay_data::rows::LandDivisionDamageRow>,
    observers: Vec<replay_data::rows::CombatLogObserverRow>,
    opened: BTreeMap<u64, i32>,
    ended: BTreeMap<u64, i32>,
    wiped: BTreeSet<(u64, u64)>,
    unrecorded: BTreeSet<i32>,
    exits: BTreeMap<u64, (u64, Option<i64>)>,
    reused: BTreeSet<u64>,
}

fn check_damage(recorded: &Recorded, report: &mut Report) {
    use replay_data::rows::CombatLogObserverKind as K;
    let whole = |combat: u64| match (recorded.opened.get(&combat), recorded.ended.get(&combat)) {
        (Some(&opened), Some(&ended)) => opened <= ended && recorded.unrecorded.range(opened..=ended).next().is_none(),
        _ => false,
    };
    let mut groups = BTreeMap::new();
    let mut expected = BTreeMap::<(u64, u64, u64), i64>::new();
    for row in &recorded.observers {
        if row.kind == K::Activity as u8 {
            groups.insert((row.combat, row.attacker, row.item), row.identity);
        }
    }
    for row in recorded.observers.iter().filter(|row| row.kind == K::ActivityDamage as u8) {
        let Some(&group) = groups.get(&(row.combat, row.attacker, row.item)) else {
            report.difference(format!("LandCombatResultObservers combat {} activity {}", row.combat, row.item), "damage without its activity", "an activity naming its army");
            continue;
        };
        *expected.entry((row.combat, group, row.identity)).or_default() += row.a;
    }
    let mut actual = BTreeMap::<(u64, u64, u64), i64>::new();
    let mut armyless = 0;
    for row in &recorded.damage {
        match row.army {
            Some(army) => *actual.entry((row.combat, army, row.target)).or_default() += row.strength_raw,
            None => armyless += 1,
        }
    }
    let (mut compared, mut partial) = (0, BTreeSet::new());
    for key in expected.keys().chain(actual.keys()).copied().collect::<BTreeSet<_>>() {
        let (combat, army, target) = key;
        if !recorded.ended.contains_key(&combat) {
            continue;
        }
        if recorded.reused.contains(&combat) {
            partial.insert(combat);
            continue;
        }
        if !whole(combat) {
            partial.insert(combat);
            continue;
        }
        if recorded.wiped.contains(&(combat, target)) {
            continue;
        }
        compared += 1;
        let (recorded_damage, game) = (actual.get(&key).copied().unwrap_or(0), expected.get(&key).copied().unwrap_or(0));
        if recorded_damage != game {
            report.difference(
                format!("LandDivisionDamage combat {combat} army {army} target {target} strength"),
                recorded_damage,
                format!("{game}, the game's own activity damage for that army and target"),
            );
        }
    }
    report.compared("LandDivisionDamage per army and target", compared);
    let mut dealt = BTreeMap::<(u64, u64), i64>::new();
    for row in &recorded.damage {
        *dealt.entry((row.id >> 16, row.target)).or_default() += row.strength_raw;
    }
    for (&(exit, target), &strength) in &dealt {
        match recorded.exits.get(&exit) {
            None => report.difference(format!("LandDivisionDamage target {target} exit {exit}"), "damage published", "only when its target leaves a combat"),
            Some((division, _)) if *division != target => report.difference(format!("LandDivisionDamage exit {exit}"), target, format!("{division}, the division that left")),
            Some((_, Some(pool))) if strength > *pool => report.difference(
                format!("LandDivisionDamage exit {exit} target {target} strength"),
                strength,
                format!("at most {pool}, the strength damage pending on it when it left"),
            ),
            Some(_) => {}
        }
    }
    report.compared("LandDivisionDamage within its target's pending strength damage", dealt.len());
    if !partial.is_empty() {
        report.limitation("a battle not recorded from its opening to its end, or a combat handle that opened or ended more than once, is not compared", format!("{} battles", partial.len()));
    }
    if armyless > 0 {
        report.limitation("the game logs no activity for a division in no army, so its damage has nothing to compare with", format!("{armyless} rows"));
    }
    report.limitation("a division destroyed inside its battle never leaves it, so its damage is never published; the game's activity for it is not compared", "LandDivisionDamage");
}

pub fn compare_edges(
    replay: &Recording,
    frame: &DecodedFrame,
    killed: &BTreeMap<u64, i32>,
    report: &mut Report,
) -> io::Result<()> {
    const SELECTED: [TableId; 2] = [TableId::LandCombatEdges, TableId::LandEventCoverage];
    let mut rows = Vec::new();
    let mut blocks = replay
        .index
        .iter()
        .filter(|b| b.branch == frame.branch && b.first_hour <= frame.hour)
        .collect::<Vec<_>>();
    blocks.sort_by_key(|b| b.first_hour);
    for b in blocks {
        replay.visit(
            &[&b],
            &SELECTED,
            |_, decoded| {
                if decoded.hour > frame.hour {
                    return Ok(false);
                }
                let [coverage] = decoded.complete::<tables::LandEventCoverage>()? else {
                    return Err(invalid("land event coverage must have one row"));
                };
                if !coverage.complete {
                    return Ok(true);
                }
                match decoded.complete::<tables::LandCombatEdges>() {
                    Ok(edges) => rows.extend_from_slice(edges),
                    Err(error) => report.limitation(
                        "land combat edges were not recorded for this hour",
                        format!("hour {}: {error}", decoded.hour),
                    ),
                }
                Ok(true)
            },
            || Ok(()),
        )?;
    }
    check_edges(&rows, killed, report);
    Ok(())
}

fn check_edges(rows: &[replay_data::rows::LandCombatEdgesRow], killed: &BTreeMap<u64, i32>, report: &mut Report) {
    let mut latest: BTreeMap<u64, i32> = BTreeMap::new();
    for row in rows {
        let Some(division) = row.division else { continue };
        if let (Some(before), Some(after)) = (row.casualties_before, row.casualties_after)
            && after < before
        {
            report.difference(
                format!("LandCombatEdges {} division {division} casualties at exit", row.id),
                after,
                format!("at least {before}, the count before its loss flush"),
            );
        }
        for value in [row.casualties_before, row.casualties_after].into_iter().flatten() {
            let held = latest.entry(division).or_insert(value);
            *held = (*held).max(value);
        }
    }
    for (&division, &recorded) in &latest {
        let Some(&saved) = killed.get(&division) else { continue };
        if saved < recorded {
            report.difference(
                format!("LandCombatEdges division {division} casualties"),
                recorded,
                format!("at most {saved}, the saved lifetime casualties"),
            );
        }
    }
    report.compared("LandCombatEdges casualties", latest.len());
    report.limitation(
        "the save keeps each division's lifetime casualties, not the count at each combat edge; it bounds the recorded counts but cannot certify one edge or an opening roster",
        "LandCombatEdges",
    );
}
