use replay_data::rows::{WingEquipmentRow, tables};
use replay_frame::frame::DecodedFrame;
use std::{
    cell::{OnceCell, RefCell},
    collections::BTreeMap,
};
use viewer_unit_reads::aircraft_model::Selected;

#[derive(Default)]
pub struct ModelMemo {
    selected: RefCell<BTreeMap<(u64, u32), Selected>>,
}

impl ModelMemo {
    pub fn resolve(
        &self,
        variant: u64,
        raw_country: u32,
        read: impl FnOnce() -> Selected,
    ) -> Selected {
        self.selected
            .borrow_mut()
            .entry((variant, raw_country))
            .or_insert_with(read)
            .clone()
    }
}

pub(super) struct Primary<'a> {
    frame: &'a DecodedFrame,
    index: OnceCell<Result<BTreeMap<u64, u64>, String>>,
}

impl<'a> Primary<'a> {
    pub(super) fn new(frame: &'a DecodedFrame) -> Self {
        Self {
            frame,
            index: OnceCell::new(),
        }
    }

    pub(super) fn get(&self, wing: u64) -> Result<Option<u64>, String> {
        self.index
            .get_or_init(|| {
                self.frame
                    .complete::<tables::WingEquipment>()
                    .map(index)
                    .map_err(|error| error.to_string())
            })
            .as_ref()
            .map(|index| index.get(&wing).copied())
            .map_err(Clone::clone)
    }
}

fn index(rows: &[WingEquipmentRow]) -> BTreeMap<u64, u64> {
    let mut best = BTreeMap::<u64, &WingEquipmentRow>::new();
    for row in rows {
        let old = best.entry(row.wing).or_insert(row);
        if row.amount_raw > old.amount_raw
            || (row.amount_raw == old.amount_raw && row.ordinal < old.ordinal)
        {
            *old = row;
        }
    }
    best.into_iter()
        .map(|(wing, row)| (wing, row.variant))
        .collect()
}
