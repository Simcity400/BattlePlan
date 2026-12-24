use crate::Source;
use crate::hour::{recorded, rows};
use content_reader_defines::defines::Defines;
use content_reader_map::province_geometry::native_fixed5_sqrt;
use naval_setup::SCALE;
use recording::{At, Generation, Refusal, TableId};
use replay_data::rows::{AirMissionInputRow, TableId as Table, tables};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;

const STOPS_ALL: i64 = 316_200;
const LEAST: i64 = 100;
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

    pub fn getting_through(&self, defines: &Defines, region: Option<u32>, (wing, planes): (u64, i64), joins: i32, leaves: Option<i32>) -> Option<[i64; 2]> {
        let Some(stopped) = self.wings.get(&wing) else { return Some([SCALE; 2]) };
        let fixed = |key| defines.fixed5("NAir", key).ok();
        let [defence, attack, speed] = [
            fixed("DISRUPTION_DEFENCE_DEFENCE_FACTOR")?,
            fixed("DISRUPTION_DEFENCE_ATTACK_FACTOR")?,
            fixed("DISRUPTION_DEFENCE_SPEED_FACTOR")?,
        ];
        let most = |key| fixed(key).filter(|&most| most > 0);
        let [most_defence, most_attack, top_speed] = [most("AIR_WING_MAX_STATS_DEFENCE")?, most("AIR_WING_MAX_STATS_ATTACK")?, most("AIR_WING_MAX_STATS_SPEED")?];
        let share = |held: &Disrupted, planes: i64| {
            let grown = |value: i64, most: i64, factor: i64| SCALE + value * SCALE / most * factor / SCALE;
            let sturdy = grown(held.defence, most_defence, defence) * grown(held.attack, most_attack, attack) / SCALE * grown(held.speed, top_speed, speed) / SCALE * planes;
            let stopped = native_fixed5_sqrt(held.by.saturating_mul(SCALE) / sturdy.max(1));
            (SCALE - stopped * SCALE / STOPS_ALL).clamp(LEAST, SCALE)
        };
        let period = i64::from(defines.int32("NAir", "HOURS_DELAY_AFTER_EACH_COMBAT").ok()?) * 2;
        let strikes = |hour: &&i32| region.is_none_or(|region| (i64::from(region) - i64::from(**hour)).rem_euclid(period.max(1)) == 0);
        let last = self.hours.last().copied()?;
        let from = joins.min(last);
        let striking = |hour: &i32| stopped.get(hour).map_or(SCALE, |held| share(held, planes));
        let flown = self.hours.range(from..leaves.unwrap_or(i32::MAX).max(from + 1)).filter(strikes).map(striking);
        let (through, hours) = flown.fold((0, 0), |(through, hours), share| (through + share, hours + 1));
        let first = self.hours.range(from..).next()?;
        let let_in = stopped.get(first).map_or(SCALE, |held| share(held, held.planes));
        Some([let_in, if hours > 0 { through / hours } else { striking(first) }])
    }
}
