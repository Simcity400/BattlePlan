use crate::Source;
use crate::hour::{recorded, rows};
use content_reader_defines::defines::Defines;
use game_naval::air::{Endurance, Interception};
use game_naval::rules::Resisting;
use naval_setup::SCALE;
use naval_setup::setup;
use recording::{At, Generation, Refusal, TableId};
use replay_data::rows::{AirMissionInputRow, TableId as Table, tables};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;

const NAVAL_STRIKES: u32 = 1 << 4 | 1 << 7;

struct Disrupted {
    by: i64,
    ready: i32,
    stats: [i64; 3],
    own: Endurance,
}

impl Disrupted {
    fn of(row: &AirMissionInputRow) -> Option<Self> {
        let normal = recorded(&row.normalization);
        let hardened = |at: usize| normal.as_ref().and_then(|normal| normal.modifiers[at].as_ref()?.raw).unwrap_or(0);
        Some(Self {
            by: recorded(&row.patrol_disruption_raw).filter(|&by| by > 0)?,
            ready: recorded(&row.effective_aircraft).filter(|&planes| planes > 0)?,
            stats: [recorded(&row.patrol_attack_raw)?, recorded(&row.patrol_defence_raw).filter(|&defence| defence > 0)?, recorded(&row.patrol_speed_raw)?],
            own: Endurance { attack: recorded(&row.patrol_wing_attack_raw).unwrap_or(0), defence: recorded(&row.patrol_wing_defence_raw).unwrap_or(0), night: hardened(0), weather: hardened(1) },
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub places: i32,
    pub elsewhere: Vec<i32>,
}

pub type Entries = BTreeMap<(u64, i32), Entry>;

impl Entry {
    fn free(&self, ready: i32) -> i32 {
        let mut left = BTreeSet::from([ready]);
        for &taken in &self.elsewhere {
            left.extend(left.clone().into_iter().map(|free| free - taken));
        }
        left.retain(|&free| free >= self.places);
        let likely = ready - self.elsewhere.iter().sum::<i32>() / 2;
        if left.contains(&self.places) { self.places } else { left.into_iter().min_by_key(|free| (free - likely).abs()).unwrap_or(self.places) }
    }
}

pub struct Reaching {
    pub stats: Option<[i64; 3]>,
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
        let asked = batch.rows(&At { revision: source.reader.revision(), line: source.line.id, hour }, &[Table::AirMissionInputs, Table::AirWings].map(TableId::from));
        let read = batch.run(None).take(asked)?;
        let rows = rows::<tables::AirMissionInputs>(&read);
        let stopped = rows.iter().filter_map(|row| Some((row.wing, Disrupted::of(row)?)));
        let ordered = |held: Option<u32>| held.map(|mission| mission & NAVAL_STRIKES != 0);
        let wings = crate::hour::rows::<tables::AirWings>(&read).iter();
        let mut strikes: BTreeMap<u64, Option<bool>> = wings.map(|row| (row.id, ordered(recorded(&row.fuel_current_type).map(i32::cast_unsigned)))).collect();
        for row in rows {
            let told = strikes.entry(row.wing).or_default();
            *told = ordered(recorded(&row.current_type)).or(*told);
        }
        let sent = |wings: &BTreeSet<u64>, unless: bool| -> Vec<u64> { wings.iter().filter(|wing| strikes.get(wing).is_some_and(|held| held.unwrap_or(true) != unless)).copied().collect() };
        let (striking, idle) = (sent(raids, false), sent(aboard, true));
        Ok::<_, Refusal>((hour, stopped.collect::<Vec<_>>(), striking, idle))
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

    pub fn getting_through(&self, defines: &Defines, region: Option<u32>, (wing, planes): (u64, i32), (start, joins): (i32, i32), leaves: Option<i32>, entries: Option<&Entries>) -> Option<Reaching> {
        let stopped = self.wings.get(&wing)?;
        let resisting = Resisting::read(|key| defines.fixed5("NAir", key)).ok()?;
        let last = self.hours.last().copied()?;
        let from = joins.max(start);
        let period = i64::from(defines.int32("NAir", "HOURS_DELAY_AFTER_EACH_COMBAT").ok()?) * 2;
        let strikes = |hour: &i32| region.is_none_or(|region| (i64::from(region) - i64::from(*hour)).rem_euclid(period.max(1)) == 0);
        let (mut shares, mut intercepted) = ([0; 2], Vec::new());
        for hour in (from..leaves.unwrap_or(last + 1).max(from + 1)).filter(strikes) {
            let met = stopped.get(&hour);
            let ready = met.map_or(planes, |met| met.ready);
            let entry = entries.and_then(|entries| entries.get(&(wing, hour)));
            let (places, free) = entry.map_or((ready, ready), |entry| (entry.places, entry.free(ready)));
            let held = Interception { hour: hour - start, disruption: met.map_or(0, |met| met.by), own: met.map_or_else(Endurance::default, |met| met.own), places, free };
            for (sum, planes) in shares.iter_mut().zip([free, planes]) {
                *sum += held.getting_through(&resisting, met.map_or([0; 3], |met| met.stats), [held.own.attack, held.own.defence], planes.into());
            }
            let Interception { hour, disruption, own: Endurance { attack, defence, night, weather }, places, free } = held;
            intercepted.push(setup::Interception { hour, disruption, attack, defence, night, weather, places, free });
        }
        let [let_in, through] = shares.map(|sum| i64::try_from(intercepted.len()).ok().filter(|&count| count > 0).map_or(SCALE, |count| sum / count));
        let stats = stopped.range(from..).next().map(|(_, met)| met.stats);
        Some(Reaching { stats, let_in, through, intercepted })
    }
}
