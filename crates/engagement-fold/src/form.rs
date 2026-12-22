use crate::engaged::Engaged;
use crate::fold::{ICON_KINDS, KINDS, Recording};
use crate::icons::Kept;
use std::collections::BTreeMap;
use std::io;

pub const NAME: &str = "map.engaged";

pub const VERSION: u32 = 1;

pub const VALUE: u16 = 0;

const SIDE: u128 = 0;
const ICON: u128 = 1;
const PLAYER: u128 = 2;
const BORROWED: u128 = 3;

const PART: u32 = 120;
const KIND: u32 = 72;
const SIDE_BIT: u32 = 64;

pub fn side_key(kind: usize, combat: u64, side: u8) -> u128 {
    (SIDE << PART) | ((kind as u128) << KIND) | (u128::from(side) << SIDE_BIT) | u128::from(combat)
}

pub fn icon_key(kind: usize, combat: u64) -> u128 {
    (ICON << PART) | ((kind as u128) << KIND) | u128::from(combat)
}

pub const PLAYER_KEY: u128 = PLAYER << PART;
pub(crate) const BORROWED_KEY: u128 = BORROWED << PART;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AtHour {
    pub sides: [BTreeMap<(u64, u8), Engaged>; KINDS],
    pub icons: [BTreeMap<u64, Kept>; ICON_KINDS],
    pub player: Option<u32>,
    pub borrowed: bool,
}

fn invalid(what: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("{NAME}: {what}"))
}

impl AtHour {
    pub fn of(fold: &Recording) -> Self {
        Self {
            sides: std::array::from_fn(|kind| fold.sides(kind).collect()),
            icons: std::array::from_fn(|kind| fold.icons(kind).clone()),
            player: fold.player(),
            borrowed: fold.borrowed(),
        }
    }

    pub fn rows_of(fold: &Recording) -> BTreeMap<u128, i64> {
        let mut rows = BTreeMap::new();
        for kind in 0..KINDS {
            for ((combat, side), value) in fold.sides(kind) {
                rows.insert(side_key(kind, combat, side), i64::from(value.code()));
            }
        }
        for kind in 0..ICON_KINDS {
            for (&combat, kept) in fold.icons(kind) {
                rows.insert(icon_key(kind, combat), kept.number());
            }
        }
        if let Some(player) = fold.player() {
            rows.insert(PLAYER_KEY, i64::from(player));
        }
        if fold.borrowed() {
            rows.insert(BORROWED_KEY, 1);
        }
        rows
    }

    pub fn rows(&self) -> BTreeMap<u128, i64> {
        let mut rows = BTreeMap::new();
        for (kind, sides) in self.sides.iter().enumerate() {
            for (&(combat, side), value) in sides {
                rows.insert(side_key(kind, combat, side), i64::from(value.code()));
            }
        }
        for (kind, icons) in self.icons.iter().enumerate() {
            for (&combat, kept) in icons {
                rows.insert(icon_key(kind, combat), kept.number());
            }
        }
        if let Some(player) = self.player {
            rows.insert(PLAYER_KEY, i64::from(player));
        }
        if self.borrowed {
            rows.insert(BORROWED_KEY, 1);
        }
        rows
    }

    pub fn read(rows: impl IntoIterator<Item = (u128, i64)>) -> io::Result<Self> {
        let mut out = Self::default();
        for (key, number) in rows {
            let kind = ((key >> KIND) & 0xff) as usize;
            let combat = key as u64;
            match key >> PART {
                SIDE => {
                    let side = ((key >> SIDE_BIT) & 1) as u8;
                    let value = u8::try_from(number).ok().and_then(Engaged::of_code).ok_or_else(|| invalid(format!("side {side} of combat {combat} holds {number}, which is no engaged flag")))?;
                    out.sides.get_mut(kind).ok_or_else(|| invalid(format!("a side names combat kind {kind}")))?.insert((combat, side), value);
                }
                ICON => {
                    let kept = Kept::of_number(number).ok_or_else(|| invalid(format!("the icon of combat {combat} holds {number}, which is no kept icon")))?;
                    out.icons.get_mut(kind).ok_or_else(|| invalid(format!("an icon names combat kind {kind}")))?.insert(combat, kept);
                }
                PLAYER => out.player = Some(u32::try_from(number).map_err(|_| invalid(format!("the recording player is {number}, which is no country slot")))?),
                BORROWED => out.borrowed = number != 0,
                part => return Err(invalid(format!("a row of part {part}, which this build does not read"))),
            }
        }
        Ok(out)
    }
}
