use std::collections::BTreeSet;
use std::sync::Arc;

use dataset::fold::{self, HOLDER_TABLES, Holding, Hour, In, Input, Seed};
use dataset::handover::{self, Kept, Scalars};
use dataset::stream::{Dark, Kind, Reading, Stream, StreamDataset};
use dataset::stream_out::SeriesOut;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape};
use game_model::raids::{launched, succeeded};
use replay_data::rows::TableId;
use views::series::part_key;
use widget_data::model::{CodecError, Reader, Writer};

pub const ABSENT: &str = "The country has no raid counted in this branch of the recording";
pub const SINCE_BREAK: &str = "Raids in hours the recording did not read are not counted, so this is the least the country raided";

pub const LAUNCHED: u32 = 0;
pub const SUCCEEDED: u32 = 1;

pub static RAIDS: Descriptor = Descriptor {
    name: "intelligence.raids",
    version: 4,
    title: "Raid tally by country",
    shape: Shape::Series,
    key: "(raider_slot << 32) | part: the raiding country's slot as the raid records it (the slot of world.countries' TAG#slot rows, which give its name, colour and flag); part 0 counts raids launched, part 1 raids that succeeded",
    columns: &[
        ColumnSpec::new(
            "launched",
            CellKind::Value,
            "Raids the country launched, each counted once when it is first seen under way or travelling: the game keeps every raid a country made in its list, ended ones too, so a raid that ended before the recording began or in hours it did not read is counted from the list at the next whole read",
        )
        .label("Launched"),
        ColumnSpec::new(
            "succeeded",
            CellKind::Value,
            "Raids the country launched that ended in success or critical success (limited success is not success), each counted once when it is first seen so ended, from the game's list of the country's raids as launched is",
        )
        .label("Succeeded"),
    ],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "The hour is dark while Raids is not complete or the recording has a gap; the counts carry across it, and the next read of the whole list counts what the break hid, since the game never removes a raid from a country's list; a raid seen on both sides of a break is counted once; a country held at the hour with no counted raid of a part is zero in that part (at least zero after a break), and a country neither held nor counted is absent; a raid whose phase or outcome is not recorded at an hour is not counted at that hour",
};

const RAID_FIELDS: [&str; 4] = ["parent_slot", "phase", "outcome", "travelled"];

pub static DATASET: StreamDataset = StreamDataset {
    descriptor: &RAIDS,
    inputs: &[Input { table: TableId::Raids, columns: &RAID_FIELDS, keyed: false }, HOLDER_TABLES[0], HOLDER_TABLES[1]],
    kind: Kind::Series,
    seed: Seed::BranchStart,
    open: |_, _| Box::new(Raids::new()),
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Episode {
    raider: u32,
    phase: i32,
    launched: bool,
    succeeded: bool,
}

pub struct Raids {
    out: SeriesOut,
    episodes: Kept<u128, Episode>,
    counts: Kept<u64, i64>,
    broken: Option<Arc<str>>,
    told: Scalars,
    fields: [usize; 4],
    holding: Holding,
    zeros: BTreeSet<u64>,
}

const SCALARS: u8 = handover::OWN;
const EPISODES: u8 = handover::OWN + 1;
const COUNTS: u8 = handover::OWN + 2;

fn put_episode(e: &Episode, w: &mut Writer) {
    w.u64(u64::from(e.raider));
    w.i64(i64::from(e.phase));
    w.bool(e.launched);
    w.bool(e.succeeded);
}

fn episode_of(r: &mut Reader<'_>) -> Result<Episode, CodecError> {
    let raider = u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber)?;
    let phase = i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)?;
    let launched = r.bool()?;
    Ok(Episode { raider, phase, launched, succeeded: r.bool()? })
}

fn put_count(n: &i64, w: &mut Writer) {
    w.i64(*n);
}

fn count_of(r: &mut Reader<'_>) -> Result<i64, CodecError> {
    r.i64()
}

impl Raids {
    pub fn new() -> Self {
        Self { out: SeriesOut::new(ABSENT), episodes: Kept::new(), counts: Kept::new(), broken: None, told: Scalars::default(), fields: RAID_FIELDS.map(|f| fold::column(TableId::Raids, f)), holding: Holding::default(), zeros: BTreeSet::new() }
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| w.opt(&self.broken, |w, why| w.str(why)))
    }

    fn broke(&mut self, why: &str) {
        if self.broken.is_none() {
            self.broken = Some(Arc::from(format!("{SINCE_BREAK}. The first break: {why}")));
        }
    }

    fn reading(&self, count: i64) -> Reading {
        match &self.broken {
            Some(why) => Reading::AtLeast(count, Arc::clone(why)),
            None => Reading::Value(count),
        }
    }

    fn place_zeros(&mut self) {
        if self.holding.refused().is_some() {
            return;
        }
        let wanted: BTreeSet<u64> = self.holding.slots().flat_map(|slot| [LAUNCHED, SUCCEEDED].map(|part| part_key(u64::from(slot), part))).filter(|key| self.counts.get(key).is_none()).collect();
        for &gone in self.zeros.difference(&wanted) {
            if self.counts.get(&gone).is_none() {
                self.out.gone(gone);
            }
        }
        for &key in &wanted {
            let reading = self.reading(0);
            self.out.set(key, reading);
        }
        self.zeros = wanted;
    }

    fn see(&mut self, rows: &In<'_>, slot: u32, key: u128, changed: &mut BTreeSet<u64>) {
        let [raider, phase, outcome, travelled] = self.fields;
        let (Some(raider), Some(phase), Some(outcome)) = (rows.number(raider, slot), rows.number(phase, slot), rows.number(outcome, slot)) else { return };
        let (raider, phase, outcome) = (raider as u32, phase as i32, outcome as i32);
        let fresh = Episode { raider, phase, launched: false, succeeded: false };
        let held = self.episodes.get(&key).copied();
        let mut episode = match held {
            Some(episode) if episode.raider == raider && phase >= episode.phase => episode,
            _ => fresh,
        };
        episode.phase = phase;
        let launch = launched(phase, rows.number(travelled, slot)) && !episode.launched;
        let success = succeeded(phase, outcome) && !episode.succeeded;
        episode.launched |= launch;
        episode.succeeded |= success;
        if held != Some(episode) {
            self.episodes.insert(key, episode);
        }
        for (counts, part) in [(launch, LAUNCHED), (success, SUCCEEDED)] {
            if counts {
                let at = part_key(u64::from(raider), part);
                *self.counts.get_or_insert_with(at, || 0) += 1;
                changed.insert(at);
            }
        }
    }
}

impl Default for Raids {
    fn default() -> Self {
        Self::new()
    }
}

impl Stream for Raids {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        let (version, refused) = (self.holding.version(), self.holding.refused().is_some());
        self.holding.update(&at.input(1), &at.input(2));
        let rows = at.input(0);
        if !rows.complete() {
            let why = rows.refusal();
            self.out.dark(Dark::Blind(Arc::from(why.as_str())));
            self.broke(&why);
            return;
        }
        let mut changed: BTreeSet<u64> = BTreeSet::new();
        let mut restored = false;
        if rows.whole || rows.moved {
            restored = self.broken.take().is_some();
            let listed = rows.rows();
            let present: BTreeSet<u128> = listed.iter().map(|&(_, key)| key).collect();
            self.episodes.retain(|key, _| present.contains(key));
            for (slot, key) in listed {
                self.see(&rows, slot, key, &mut changed);
            }
        } else {
            for &(_, key) in rows.deleted() {
                self.episodes.remove(&key);
            }
            for (slot, key) in rows.touched() {
                self.see(&rows, slot, key, &mut changed);
            }
        }
        let relist = self.out.lit() || restored;
        let shown: Vec<(u64, i64)> = if relist { self.counts.iter().map(|(&k, &v)| (k, v)).collect() } else { changed.iter().map(|k| (*k, self.counts.get(k).copied().unwrap_or_default())).collect() };
        for (key, count) in shown {
            let reading = self.reading(count);
            self.out.set(key, reading);
        }
        if relist || refused || version != self.holding.version() {
            self.place_zeros();
        }
    }

    fn gap(&mut self, hour: i32, reason: &str) {
        self.out.begin(hour);
        self.out.dark(Dark::Gap(Arc::from(reason)));
        self.broke(reason);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.episodes.settle();
        self.counts.settle();
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out);
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(SCALARS, 0), self.scalars().as_slice());
        self.out.export(handover::SERIES, out) && self.episodes.export(EPISODES, out, put_episode) && self.counts.export(COUNTS, out, put_count)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[SCALARS, handover::SERIES, EPISODES, COUNTS])?;
        let mut scalars = handover::of(records, SCALARS);
        let (Some((0, bytes)), None) = (scalars.next(), scalars.next()) else {
            return Err("the raids' loose fields are not one record".to_owned());
        };
        self.broken = handover::read("raids' fields", bytes, |r| r.opt(|r| r.str()))?;
        self.told.import();
        self.out.import(handover::SERIES, records)?;
        self.episodes.import(EPISODES, records, episode_of)?;
        self.counts.import(COUNTS, records, count_of)?;
        self.zeros = self.out.keys().filter(|key| self.counts.get(key).is_none()).collect();
        Ok(())
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(SCALARS, 0), self.scalars(), out);
        let series = self.out.changed(handover::SERIES, out);
        let episodes = self.episodes.changed(EPISODES, out, put_episode);
        let counts = self.counts.changed(COUNTS, out, put_count);
        scalars && series && episodes && counts
    }
}
