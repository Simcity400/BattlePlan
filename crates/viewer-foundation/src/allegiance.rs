use std::{collections::BTreeMap, io};

use replay_data::{rows::Recorded, rows::tables};
use replay_frame::frame::{DecodedFrame, DecodedSource};

use super::{
    tables::{Available, rows},
    visibility::Relations,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tints {
    pub ours: [f32; 4],
    pub allied: [f32; 4],
    pub enemy: [f32; 4],
    pub other: [f32; 4],
}

impl Tints {
    pub fn read(defines: &content_reader_defines::defines::Defines) -> io::Result<Self> {
        let color = |name: &str| -> io::Result<[f32; 4]> {
            let values = defines.numbers("NGraphics", name)?;
            <[f64; 4]>::try_from(values)
                .map(|rgba| rgba.map(|value| value as f32))
                .map_err(|_| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("NDefines.NGraphics.{name} is not four numbers"),
                    )
                })
        };
        Ok(Self {
            ours: color("COUNTER_MODE_ALLEGIANCE_OURS")?,
            allied: color("COUNTER_MODE_ALLEGIANCE_ALLIED")?,
            enemy: color("COUNTER_MODE_ALLEGIANCE_ENEMY")?,
            other: color("COUNTER_MODE_ALLEGIANCE_OTHER")?,
        })
    }

    pub fn of(&self, side: Allegiance) -> [f32; 4] {
        match side {
            Allegiance::Enemy => self.enemy,
            Allegiance::Allied => self.allied,
            Allegiance::Ours => self.ours,
            Allegiance::Other => self.other,
        }
    }

}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Allegiance {
    Enemy,
    Allied,
    Ours,
    Other,
}

impl Allegiance {
    pub fn index(self) -> u32 {
        match self {
            Allegiance::Enemy => 0,
            Allegiance::Allied => 1,
            Allegiance::Ours => 2,
            Allegiance::Other => 4,
        }
    }
}

pub fn perspective(frame: &DecodedFrame, links: &BTreeMap<u32, u32>) -> io::Result<Option<u32>> {
    let Ok([player]) = frame.complete::<tables::LocalPlayer>() else {
        return Ok(None);
    };
    Ok(player
        .viewing_country()
        .and_then(|raw| links.get(&raw).copied()))
}

pub use dashboard_text::triggers::ongoing;

pub fn war_table(
    frame: &DecodedFrame,
    links: &BTreeMap<u32, u32>,
    ours: u32,
) -> io::Result<BTreeMap<u32, Allegiance>> {
    let mut table = BTreeMap::new();
    table.insert(ours, Allegiance::Ours);
    for war in rows::<tables::WarRelations>(frame)?.rows() {
        if !ongoing(war.start_hour, war.end_hour, frame.hour) {
            continue;
        }
        let (first, second) = (
            links.get(&war.first_country).copied(),
            links.get(&war.second_country).copied(),
        );
        let other = match (first, second) {
            (Some(a), Some(b)) if a == ours => Some(b),
            (Some(a), Some(b)) if b == ours => Some(a),
            _ => None,
        };
        if let Some(other) = other.filter(|slot| *slot != ours) {
            table.insert(other, Allegiance::Enemy);
        }
    }
    Ok(table)
}

pub fn counter_table(
    relations: &Relations,
    links: &BTreeMap<u32, u32>,
    ours: u32,
) -> BTreeMap<u32, Allegiance> {
    let mut table = BTreeMap::from([(ours, Allegiance::Ours)]);
    for &slot in links.values() {
        let side = if slot == ours {
            Allegiance::Ours
        } else if relations.shared(ours, slot) {
            Allegiance::Allied
        } else if relations.at_war(ours, slot) {
            Allegiance::Enemy
        } else {
            Allegiance::Other
        };
        table.insert(slot, side);
    }
    table
}

pub struct NativeRelations {
    countries: BTreeMap<u32, NativeCountryRelations>,
    missing: String,
}

struct NativeCountryRelations {
    co_belligerents: Result<Vec<u32>, String>,
    zero_war: Result<[u8; 2], String>,
}

impl NativeRelations {
    pub fn read(frame: &dyn DecodedSource, links: &BTreeMap<u32, u32>) -> io::Result<Self> {
        let table = rows::<tables::CountryCounterInputs>(frame)?;
        let missing = match &table {
            Available::Complete(_) => "CountryCounterInputs has no row for this owner".into(),
            Available::Truncated { missing, .. } => format!(
                "CountryCounterInputs is truncated ({missing} rows not reached) and has no row for this owner"
            ),
            Available::Unavailable { reason } => {
                format!("CountryCounterInputs is unavailable ({reason})")
            }
            Available::NotRecorded { mode } => {
                format!("CountryCounterInputs is not recorded in a {mode} recording")
            }
        };
        let mut countries = BTreeMap::new();
        for row in table.rows() {
            let Some(&slot) = links.get(&row.country) else {
                continue;
            };
            let co_belligerents =
                native_input(&row.co_belligerents, "CountryCounterInputs.co_belligerents")
                    .and_then(|targets| {
                        if !targets.windows(2).all(|pair| pair[0] < pair[1]) {
                            return Err(
                                "CountryCounterInputs.co_belligerents is not sorted and unique"
                                    .into(),
                            );
                        }
                        Ok(targets)
                    });
            let zero_war =
                native_input(&row.zero_war, "CountryCounterInputs.zero_war").and_then(|value| {
                    match value {
                        [0, 0] | [1, _] => Ok(value),
                        _ => {
                            Err("CountryCounterInputs.zero_war has invalid pointer presence".into())
                        }
                    }
                });
            match countries.entry(slot) {
                std::collections::btree_map::Entry::Vacant(entry) => {
                    entry.insert(NativeCountryRelations {
                        co_belligerents,
                        zero_war,
                    });
                }
                std::collections::btree_map::Entry::Occupied(mut entry) => {
                    let why = "CountryCounterInputs has multiple rows for this canonical owner";
                    entry.insert(NativeCountryRelations {
                        co_belligerents: Err(why.into()),
                        zero_war: Err(why.into()),
                    });
                }
            }
        }
        Ok(Self { countries, missing })
    }

    fn country(&self, owner: u32) -> Result<&NativeCountryRelations, String> {
        self.countries
            .get(&owner)
            .ok_or_else(|| format!("country slot {owner}: {}", self.missing))
    }

    pub fn co_belligerent(&self, owner: u32, target: u32) -> Result<bool, String> {
        let targets = self
            .country(owner)?
            .co_belligerents
            .as_ref()
            .map_err(|why| format!("country slot {owner}: {why}"))?;
        Ok(targets.binary_search(&target).is_ok())
    }

    pub fn zero_at_war(&self, owner: u32) -> Result<bool, String> {
        let &[present, retired] = self
            .country(owner)?
            .zero_war
            .as_ref()
            .map_err(|why| format!("country slot {owner}: {why}"))?;
        Ok(present != 0 && retired == 0)
    }
}

fn native_input<T: Clone>(value: &Recorded<Option<T>>, field: &str) -> Result<T, String> {
    value
        .require(field)?
        .clone()
        .ok_or_else(|| format!("{field} was refused during capture"))
}
