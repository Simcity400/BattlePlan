use crate::Source;
use crate::hour::{recorded, rows};
use content_reader_defines::defines::Defines;
use game_naval::air::Interception;
use naval_setup::SCALE;
use naval_setup::setup;
use recording::{At, Generation, Refusal, TableId};
use replay_data::rows::{AirMissionInputRow, TableId as Table, tables};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;

const NAVAL_STRIKES: u32 = 1 << 4 | 1 << 7;

struct Disrupted {
    by: i64,
    planes: i64,
    attack: i64,
    defence: i64,
    speed: i64,
}

impl Disrupted {
    fn of(row: &AirMissionInputRow) -> Option<Self> {
        Some(Self {
            by: recorded(&row.patrol_disruption_raw).filter(|&by| by > 0)?,
            planes: recorded(&row.effective_aircraft).filter(|&planes| planes > 0)?.into(),
            attack: recorded(&row.patrol_attack_raw)?,
            defence: recorded(&row.patrol_defence_raw).filter(|&defence| defence > 0)?,
            speed: recorded(&row.patrol_speed_raw)?,
        })
    }
}

pub struct Reaching {
    pub let_in: i64,
    pub through: i64,
    pub intercepted: Vec<setup::Interception>,
}

#[derive(Default)]
pub struct Interceptions {
    hours: BTreeSet<i32>,
    wings: BTreeMap<u64, BTreeMap<i32, Disrupted>>,
    striking: BTreeMap<u64, i32>,
    idle: BTreeMap<u64, Vec<[i32; 2]>>,
}

pub fn read(source: &Source<'_>, hours: RangeInclusive<i32>, raids: &BTreeSet<u64>, aboard: &BTreeSet<u64>) -> Result<Interceptions, Refusal> {
    let hours: BTreeSet<i32> = hours.collect();
    let read = source.reader.spread(hours.iter().copied().collect(), |hour| {
        let generation = Generation::new(0);
        let mut batch = source.reader.batch(&generation);
        let asked = batch.rows(&At { revision: source.reader.revision(), line: source.line.id, hour }, &[TableId::from(Table::AirMissionInputs)]);
        let read = batch.run(None).take(asked)?;
        let rows = rows::<tables::AirMissionInputs>(&read);
        let stopped = rows.iter().filter_map(|row| Some((row.wing, Disrupted::of(row)?)));
        let told = |row: &AirMissionInputRow| recorded(&row.current_type).is_none_or(|mission| mission & NAVAL_STRIKES != 0);
        let striking = rows.iter().filter(|row| raids.contains(&row.wing) && told(row));
        let idle = rows.iter().filter(|row| aboard.contains(&row.wing) && !told(row));
        Ok::<_, Refusal>((hour, stopped.collect::<Vec<_>>(), striking.map(|row| row.wing).collect::<Vec<_>>(), idle.map(|row| row.wing).collect::<Vec<_>>()))
    });
    let mut found = Interceptions { hours, ..Interceptions::default() };
    for stopped in read {
        let (hour, stopped, striking, idle) = stopped?;
        for wing in idle {
            let spans = found.idle.entry(wing).or_default();
            match spans.last_mut().filter(|[_, to]| *to == hour) {
                Some([_, to]) => *to += 1,
                None => spans.push([hour, hour + 1]),
            }
        }
        for wing in striking {
            found.striking.entry(wing).and_modify(|last| *last = hour.max(*last)).or_insert(hour);
        }
        for (wing, disrupted) in stopped {
            found.wings.entry(wing).or_default().insert(hour, disrupted);
        }
    }
    Ok(found)
}

impl Interceptions {
    pub(crate) fn idle(&self, wing: u64, start: i32) -> Vec<[i32; 2]> {
        self.idle.get(&wing).into_iter().flatten().map(|span| span.map(|hour| hour - start)).collect()
    }

    pub(crate) fn stands_down(&self, wing: u64) -> Option<i32> {
        let last = self.striking.get(&wing).copied()?;
        (Some(last) != self.hours.last().copied()).then_some(last + 1)
    }

    pub fn getting_through(&self, defines: &Defines, region: Option<u32>, (wing, planes): (u64, i64), (start, joins): (i32, i32), leaves: Option<i32>) -> Option<Reaching> {
        let Some(stopped) = self.wings.get(&wing) else { return Some(Reaching { let_in: SCALE, through: SCALE, intercepted: Vec::new() }) };
        let fixed = |key| defines.fixed5("NAir", key).ok();
        let [defence, attack, speed] = [
            fixed("DISRUPTION_DEFENCE_DEFENCE_FACTOR")?,
            fixed("DISRUPTION_DEFENCE_ATTACK_FACTOR")?,
            fixed("DISRUPTION_DEFENCE_SPEED_FACTOR")?,
        ];
        let most = |key| fixed(key).filter(|&most| most > 0);
        let [most_defence, most_attack, top_speed] = [most("AIR_WING_MAX_STATS_DEFENCE")?, most("AIR_WING_MAX_STATS_ATTACK")?, most("AIR_WING_MAX_STATS_SPEED")?];
        let last = self.hours.last().copied()?;
        let from = joins.max(start);
        let met = |hour: i32| {
            let grown = |value: i64, most: i64, factor: i64| SCALE + value * SCALE / most * factor / SCALE;
            let held = stopped.get(&hour);
            let sturdy = |held: &Disrupted| grown(held.defence, most_defence, defence) * grown(held.attack, most_attack, attack) / SCALE * grown(held.speed, top_speed, speed) / SCALE;
            Interception { hour: hour - start, disruption: held.map_or(0, |held| held.by), sturdiness: held.map_or(SCALE, sturdy) }
        };
        let period = i64::from(defines.int32("NAir", "HOURS_DELAY_AFTER_EACH_COMBAT").ok()?) * 2;
        let strikes = |hour: &i32| region.is_none_or(|region| (i64::from(region) - i64::from(*hour)).rem_euclid(period.max(1)) == 0);
        let intercepted: Vec<Interception> = (from..leaves.unwrap_or(last + 1).max(from + 1)).filter(strikes).map(met).collect();
        let shares: Vec<i64> = intercepted.iter().map(|held| held.getting_through(planes)).collect();
        let through = i64::try_from(shares.len()).ok().filter(|&count| count > 0).map_or_else(|| met(from).getting_through(planes), |count| shares.iter().sum::<i64>() / count);
        let intercepted = intercepted.into_iter().map(|Interception { hour, disruption, sturdiness }| setup::Interception { hour, disruption, sturdiness }).collect();
        let assigned = stopped.get(&joins).map_or(planes, |held| held.planes);
        Some(Reaching { let_in: met(joins).getting_through(assigned), through, intercepted })
    }
}
