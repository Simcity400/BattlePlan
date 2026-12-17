
use replay_data::{rows::Recorded, rows::tables};
use replay_frame::frame::DecodedFrame;

const LISTED: usize = 40;

pub(super) struct Checker {
    terrains: Result<Vec<i64>, String>,
    rows: u64,
    terrain_equal: u64,
    scalar_equal: u64,
    mismatches: u64,
    underivable: u64,
    unavailable_hours: u64,
    listed: Vec<String>,
}

impl Checker {
    pub(super) fn new(terrains: Result<Vec<i64>, String>) -> Self {
        Self {
            terrains,
            rows: 0,
            terrain_equal: 0,
            scalar_equal: 0,
            mismatches: 0,
            underivable: 0,
            unavailable_hours: 0,
            listed: Vec::new(),
        }
    }

    fn mismatch(&mut self, frame: &DecodedFrame, division: u64, what: String) {
        self.mismatches += 1;
        if self.listed.len() < LISTED {
            self.listed.push(format!(
                "branch {} hour {} division {division:#x}: {what}",
                frame.branch, frame.hour
            ));
        }
    }

    pub(super) fn observe(&mut self, frame: &DecodedFrame) {
        let Ok(rows) = frame.complete::<tables::DivisionStatus>() else {
            self.unavailable_hours += 1;
            return;
        };
        let terrains = self.terrains.clone();
        for row in rows {
            let Recorded::Value(witness) = &row.attack else {
                continue;
            };
            let Some(witness) = witness.get() else {
                continue;
            };
            self.rows += 1;
            let (Ok(terrains), Recorded::Value(Some(stats))) = (&terrains, &row.attack_stats)
            else {
                self.underivable += 1;
                continue;
            };
            self.underivable += u64::from(witness.terrain.is_none());
            for terrain in witness.terrain.iter().flatten() {
                let Some(witnessed) = terrain.attack else {
                    self.underivable += 1;
                    continue;
                };
                let at = usize::try_from(terrain.terrain)
                    .ok()
                    .and_then(|index| index.checked_sub(1));
                let derived =
                    at.and_then(|at| Some(stats.terrain.get(at)?.wrapping_add(*terrains.get(at)?)));
                match derived {
                    None => self.underivable += 1,
                    Some(derived) if derived == witnessed => self.terrain_equal += 1,
                    Some(derived) => self.mismatch(
                        frame,
                        row.division,
                        format!(
                            "terrain {}: derived {derived}, witnessed {witnessed}",
                            terrain.terrain
                        ),
                    ),
                }
            }
            let scalars = [
                ("river", Some(stats.river[0]), witness.stats.river[0]),
                ("river second", Some(stats.river[1]), witness.stats.river[1]),
                ("fort", Some(stats.fort[0]), witness.stats.fort[0]),
                ("fort second", Some(stats.fort[1]), witness.stats.fort[1]),
                ("snow", Some(stats.snow), witness.stats.snow),
                ("night", Some(stats.night), witness.stats.night),
                (
                    "acclimatization",
                    match row.weather_factor {
                        Recorded::Value(factor) => factor,
                        Recorded::NotRecorded => None,
                    },
                    witness.acclimatization,
                ),
            ];
            for (name, recorded, witnessed) in scalars {
                if recorded.is_none() && witnessed.is_none() {
                    self.underivable += 1;
                } else if recorded == witnessed {
                    self.scalar_equal += 1;
                } else {
                    self.mismatch(
                        frame,
                        row.division,
                        format!("{name}: recorded {recorded:?}, witnessed {witnessed:?}"),
                    );
                }
            }
        }
    }

    pub(super) fn failures(&self) -> [u64; 2] {
        [self.mismatches, self.underivable + self.unavailable_hours]
    }

    pub(super) fn print(&self) {
        match &self.terrains {
            Err(reason) => println!("attack operands: content terrains unavailable ({reason})"),
            Ok(_) => {
                println!(
                    "attack operands: {} witnessed rows; terrain values equal {}, scalars equal {}, differing {}, underivable terrains {}",
                    self.rows,
                    self.terrain_equal,
                    self.scalar_equal,
                    self.mismatches,
                    self.underivable
                );
                for line in &self.listed {
                    println!("  mismatch: {line}");
                }
            }
        }
    }
}
