
use recorder_derive_framework::framework::{Columns, Hour, Output, Read, Rows, Value, Watch, Writer, columns};
use replay_columnar::leaf::{Reader, Writer as Bytes};
use replay_data::rows::{CountryExperienceGainRow, CountryExperienceRow, TableId};
use std::{
    collections::{HashMap, VecDeque},
    io,
};

fn invalid(what: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.into())
}

pub(crate) const DAY_HOURS: i32 = 24;

const BANKED: [usize; 3] = columns::<CountryExperienceRow, 3>(["army_raw", "navy_raw", "air_raw"]);
const GAINS: [usize; 4] = columns::<CountryExperienceGainRow, 4>(["army_raw", "navy_raw", "air_raw", "complete"]);

const READS: &[Read] = &[
    Read {
        table: TableId::CountryExperience,
        columns: Columns::These(&BANKED),
        watch: Watch::EveryRead,
        required: true,
    },
    Read {
        table: TableId::CountryExperienceGains,
        columns: Columns::These(&GAINS),
        watch: Watch::Changed,
        required: false,
    },
];

type Amounts = [i64; 3];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Country {
    reads: VecDeque<(i32, Amounts)>,
    runs: VecDeque<(i32, Amounts)>,
    last_written: Option<(Option<[i128; 3]>, Option<[i128; 3]>)>,
}

#[derive(Default)]
pub struct Experience {
    countries: HashMap<u32, Country>,
    instances: HashMap<u32, Vec<u32>>,
    stale: bool,
    gains: bool,
    last: Option<i32>,
}

fn trim(runs: &mut VecDeque<(i32, Amounts)>, first: i32) {
    while runs.get(1).is_some_and(|(start, _)| *start <= first) {
        runs.pop_front();
    }
}

fn gained(runs: &mut VecDeque<(i32, Amounts)>, hour: i32) -> Option<[i128; 3]> {
    let first = hour - (DAY_HOURS - 1);
    trim(runs, first);
    if runs.front()?.0 > first {
        return None;
    }
    let mut sum = [0_i128; 3];
    let mut end = i64::from(hour) + 1;
    for &(start, values) in runs.iter().rev() {
        let from = i64::from(start.max(first));
        for (total, value) in sum.iter_mut().zip(values) {
            *total += i128::from(value) * i128::from(end - from);
        }
        end = from;
    }
    Some(sum)
}

fn changed(reads: &VecDeque<(i32, Amounts)>, hour: i32, banked: Amounts) -> Option<[i128; 3]> {
    let (_, before) = reads.iter().find(|(at, _)| *at == hour - DAY_HOURS)?;
    Some(std::array::from_fn(|at| i128::from(banked[at]) - i128::from(before[at])))
}

fn i32_at(reader: &mut Reader<'_>) -> io::Result<i32> {
    Ok(i32::from_le_bytes(reader.raw(4)?.try_into().expect("4 bytes")))
}

fn cell(value: Option<i128>) -> Value {
    value.and_then(|value| i64::try_from(value).ok()).map_or(Value::Unrecorded, Value::I64)
}

fn cells(change: Option<[i128; 3]>, gain: Option<[i128; 3]>) -> Vec<Value> {
    let change = change.map_or([None; 3], |values| values.map(Some));
    let gain = gain.map_or([None; 3], |values| values.map(Some));
    change.into_iter().chain(gain).map(cell).collect()
}

impl Experience {
    fn index(&mut self, hour: &Hour<'_>) {
        self.instances.clear();
        let table = hour.table(TableId::CountryExperienceGains);
        for key in table.rows().filter_map(|slot| table.key(slot)) {
            self.instances.entry((key >> 32) as u32).or_default().push(key as u32);
        }
        self.stale = false;
    }

    fn reindex(&mut self, hour: &Hour<'_>, touched: &mut Vec<u32>) {
        let table = hour.table(TableId::CountryExperienceGains);
        for key in hour.deleted_keys(TableId::CountryExperienceGains) {
            let country = (key >> 32) as u32;
            if let Some(held) = self.instances.get_mut(&country) {
                held.retain(|&instance| instance != key as u32);
                if held.is_empty() {
                    self.instances.remove(&country);
                }
            }
            touched.push(country);
        }
        for &slot in &hour.changes(TableId::CountryExperienceGains).inserted {
            let Some(key) = table.key(slot) else { continue };
            let held = self.instances.entry((key >> 32) as u32).or_default();
            if !held.contains(&(key as u32)) {
                held.push(key as u32);
            }
        }
    }

    fn gain(&self, hour: &Hour<'_>, country: u32) -> Option<Amounts> {
        let [instance] = self.instances.get(&country)?.as_slice() else { return None };
        let table = hour.table(TableId::CountryExperienceGains);
        let slot = table.slot(u128::from(country) << 32 | u128::from(*instance))?;
        if table.number(GAINS[3], slot)? != 1 {
            return None;
        }
        Some([table.number(GAINS[0], slot)?, table.number(GAINS[1], slot)?, table.number(GAINS[2], slot)?])
    }

    fn step(&mut self, hour: &Hour<'_>, country: u32) {
        let value = self.gain(hour, country);
        let held = self.countries.entry(country).or_default();
        match value {
            Some(value) => {
                if held.runs.back().is_none_or(|(_, last)| *last != value) {
                    held.runs.push_back((hour.hour, value));
                }
                trim(&mut held.runs, hour.hour - (DAY_HOURS - 1));
            }
            None => held.runs.clear(),
        }
    }
}

impl Writer for Experience {
    fn name(&self) -> &'static str {
        "Experience"
    }

    fn version(&self) -> u32 {
        1
    }

    fn tables(&self) -> &'static [Output] {
        &[Output::State(TableId::CountryExperienceDaily)]
    }

    fn reads(&self) -> &'static [Read] {
        READS
    }

    fn hourly(&self) -> bool {
        true
    }

    fn start(&mut self) {
        *self = Self::default();
    }

    fn hour(&mut self, hour: &Hour<'_>, out: &mut Rows) -> io::Result<()> {
        let at = hour.hour;
        let whole = hour.fresh || self.last.is_none_or(|last| last + 1 != at);
        self.last = Some(at);
        if whole {
            self.countries.clear();
        }
        let gains = hour.complete(TableId::CountryExperienceGains);
        if !gains {
            if self.gains {
                self.countries.values_mut().for_each(|country| country.runs.clear());
            }
            self.instances.clear();
        } else if whole || !self.gains || self.stale {
            self.index(hour);
            let countries: Vec<u32> = self.instances.keys().copied().collect();
            for country in countries {
                self.step(hour, country);
            }
        } else {
            let table = hour.table(TableId::CountryExperienceGains);
            let mut touched: Vec<u32> = hour
                .written_rows(TableId::CountryExperienceGains, Columns::These(&GAINS))
                .into_iter()
                .filter_map(|slot| table.key(slot))
                .map(|key| (key >> 32) as u32)
                .collect();
            self.reindex(hour, &mut touched);
            touched.sort_unstable();
            touched.dedup();
            for country in touched {
                self.step(hour, country);
            }
        }
        self.gains = gains;
        self.countries.retain(|_, country| !country.reads.is_empty() || !country.runs.is_empty());
        for key in hour.deleted_keys(TableId::CountryExperience) {
            self.countries.remove(&(key as u32));
            out.delete(TableId::CountryExperienceDaily, key);
        }
        let banked = hour.table(TableId::CountryExperience);
        let read = banked.sampled_at() == Some(at);
        if !read && !whole {
            return Ok(());
        }
        for slot in banked.rows() {
            let Some(key) = banked.key(slot) else { continue };
            let country = self.countries.entry(key as u32).or_default();
            let amounts = BANKED.map(|column| banked.number(column, slot));
            let (change, gain) = match (read, amounts) {
                (true, [Some(army), Some(navy), Some(air)]) => {
                    let amounts = [army, navy, air];
                    country.reads.retain(|(earlier, _)| at - earlier <= DAY_HOURS);
                    let change = changed(&country.reads, at, amounts);
                    country.reads.push_back((at, amounts));
                    (change, gained(&mut country.runs, at))
                }
                (true, _) => (None, gained(&mut country.runs, at)),
                (false, _) => (None, None),
            };
            if country.last_written != Some((change, gain)) {
                country.last_written = Some((change, gain));
                out.set(TableId::CountryExperienceDaily, key, cells(change, gain));
            }
        }
        self.countries.retain(|_, country| !country.reads.is_empty() || !country.runs.is_empty());
        Ok(())
    }

    fn save(&self, blob: &mut Bytes) -> io::Result<()> {
        match self.last {
            Some(last) => {
                blob.u8(1)?;
                blob.raw(&last.to_le_bytes())?;
            }
            None => blob.u8(0)?,
        }
        blob.u8(u8::from(self.gains))?;
        let mut countries: Vec<(&u32, &Country)> = self.countries.iter().collect();
        countries.sort_unstable_by_key(|(id, _)| **id);
        blob.varint(countries.len() as u64)?;
        for (id, country) in countries {
            blob.varint(u64::from(*id))?;
            for entries in [&country.reads, &country.runs] {
                blob.varint(entries.len() as u64)?;
                for (hour, amounts) in entries {
                    blob.raw(&hour.to_le_bytes())?;
                    for amount in amounts {
                        blob.raw(&amount.to_le_bytes())?;
                    }
                }
            }
        }
        Ok(())
    }

    fn load(&mut self, blob: &[u8]) -> io::Result<()> {
        *self = Self::default();
        let mut reader = Reader::new(blob);
        self.last = match reader.u8()? {
            0 => None,
            _ => Some(i32_at(&mut reader)?),
        };
        self.gains = reader.u8()? != 0;
        let count = reader.count()?;
        if count > blob.len() {
            return Err(invalid("Experience's state counts more countries than it holds"));
        }
        for _ in 0..count {
            let id = reader.varint_u32()?;
            let mut country = Country::default();
            for entries in [&mut country.reads, &mut country.runs] {
                let length = reader.count()?;
                if length > DAY_HOURS as usize + 1 {
                    return Err(invalid("Experience's state holds more than a day of one country"));
                }
                for _ in 0..length {
                    let hour = i32_at(&mut reader)?;
                    let mut amounts = [0; 3];
                    for amount in &mut amounts {
                        *amount = i64::from_le_bytes(reader.raw(8)?.try_into().expect("8 bytes"));
                    }
                    entries.push_back((hour, amounts));
                }
            }
            self.countries.insert(id, country);
        }
        reader.finish()?;
        self.stale = true;
        Ok(())
    }
}
