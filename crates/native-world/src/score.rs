use std::collections::BTreeSet;
use std::sync::Arc;

use dataset::fold::{self, Facts, Hour, Input, Seed};
use dataset::stream::{Dark, Kind, Reading, Stream, StreamDataset};
use dataset::stream_out::SeriesOut;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Instance, Shape};
use replay_data::rows::{CountryGameScoreRow, TableId};

pub const ABSENT: &str = "CountryGameScores holds no row for this country at this hour";

pub const TOTAL: ColumnSpec = ColumnSpec::new("total", CellKind::Value, "The country's total game score in points; the recording holds hundred-thousandths of a point").label("Total score").decimals(5);

pub static SCORE: Descriptor = Descriptor {
    name: "world.score",
    version: 2,
    title: "Game score by country",
    shape: Shape::Series,
    key: "The recording's own country id, as CountryGameScores holds it; names and colours come from world.countries",
    columns: &[TOTAL],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "A score the recording does not hold is not recorded with the recording's reason; a country without a row is absent from the hour, never zero",
};

pub static DATASET: StreamDataset = StreamDataset {
    descriptor: &SCORE,
    inputs: &[Input { table: TableId::CountryGameScores, columns: &["total", "total_reason"], keyed: false }],
    kind: Kind::Series,
    seed: Seed::HourBefore,
    open,
};

fn open(_: &Instance, _: &Facts) -> Box<dyn Stream> {
    Box::new(Score::new())
}

pub struct Score {
    out: SeriesOut,
    total: usize,
    reason: usize,
}

impl Default for Score {
    fn default() -> Self {
        Self::new()
    }
}

impl Score {
    pub fn new() -> Self {
        Self { out: SeriesOut::new(ABSENT), total: fold::column(TableId::CountryGameScores, "total"), reason: fold::column(TableId::CountryGameScores, "total_reason") }
    }

    fn reading(&self, scores: &fold::In<'_>, slot: u32) -> Reading {
        match scores.number(self.total, slot) {
            Some(total) => Reading::Value(total),
            None => {
                let code = scores.number(self.reason, slot).and_then(|c| usize::try_from(c).ok()).unwrap_or(0);
                Reading::Missing(Arc::from(match CountryGameScoreRow::REASONS.get(code).filter(|why| !why.is_empty()) {
                    Some(why) => format!("The total score was not recorded: {why}"),
                    None => "The total score was not recorded at this hour".to_owned(),
                }))
            }
        }
    }
}

impl Stream for Score {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        let scores = at.input(0);
        if !scores.complete() {
            self.out.dark(Dark::Blind(Arc::from(scores.refusal(TableId::CountryGameScores))));
            return;
        }
        let listing = self.out.lit();
        if listing || scores.whole {
            let rows = scores.rows();
            let present: BTreeSet<u64> = rows.iter().map(|&(_, key)| key as u64).collect();
            let gone: Vec<u64> = self.out.keys().filter(|key| !present.contains(key)).collect();
            for key in gone {
                self.out.gone(key);
            }
            for (slot, key) in rows {
                let reading = self.reading(&scores, slot);
                self.out.set(key as u64, reading);
            }
            return;
        }
        for &(_, key) in scores.deleted() {
            self.out.gone(key as u64);
        }
        for (slot, key) in scores.touched() {
            let reading = self.reading(&scores, slot);
            self.out.set(key as u64, reading);
        }
    }

    fn gap(&mut self, hour: i32, reason: &str) {
        self.out.begin(hour);
        self.out.dark(Dark::Gap(Arc::from(reason)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out);
    }
}
