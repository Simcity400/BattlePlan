use std::collections::HashMap;
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::designs::Designs;
use dataset::fold::{self, Holder, Holders, Hour, In, Input};
use dataset::rows::reason;
use dataset::Names;
use game_model::place_names::victory_point_keys;
use replay_data::rows::TableId;
use widget_core::{Bound, Text, TextValue};

use crate::ships::text;

pub const INPUTS: [Input; 3] = [
    Input { table: TableId::Provinces, columns: &["state"], keyed: true },
    Input { table: TableId::ProvinceNames, columns: &["name"], keyed: true },
    Input { table: TableId::States, columns: &["owner", "custom_name", "owner_name"], keyed: true },
];

pub const NOT_LOCALISED: &str = "The province's recorded name is not a name the recording's localisation holds";
pub const NO_STATE: &str = "This province belongs to no state, and the recording's definitions do not yet map a province to its strategic region";
const STATE_NOT_TEXT: &str = "The state's recorded name is not text";

pub struct Places {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    first: usize,
    state: usize,
    rename: usize,
    owner: usize,
    custom: usize,
    owner_name: usize,
    memo: HashMap<u32, TextValue>,
}

fn found(input: &In<'_>, key: u128) -> Option<u32> {
    input.find(key).filter(|&row| input.witnessed(row))
}

fn not_recorded(why: &str) -> TextValue {
    TextValue::NotRecorded(reason(why))
}

fn partial(shown: &str, why: &str) -> TextValue {
    Text::new(shown).map_or_else(|_| not_recorded(why), |text| TextValue::Partial { text, reason: reason(why), bound: Bound::Partial })
}

impl Places {
    pub fn new(names: Arc<Names>, definitions: Arc<Definitions>, first: usize) -> Self {
        Self {
            names,
            definitions,
            first,
            state: fold::column(TableId::Provinces, "state"),
            rename: fold::column(TableId::ProvinceNames, "name"),
            owner: fold::column(TableId::States, "owner"),
            custom: fold::column(TableId::States, "custom_name"),
            owner_name: fold::column(TableId::States, "owner_name"),
            memo: HashMap::new(),
        }
    }

    pub fn changed(&self, at: &Hour<'_>) -> bool {
        (self.first..self.first + INPUTS.len()).any(|input| {
            let input = at.input(input);
            input.whole || input.moved || !input.quiet()
        })
    }

    pub fn forget(&mut self) {
        self.memo.clear();
    }

    pub fn port(&mut self, at: &Hour<'_>, holders: &Holders, designs: &Designs, province: u32) -> TextValue {
        if let Some(name) = self.memo.get(&province) {
            return name.clone();
        }
        let name = self.resolve(at, holders, designs, province);
        self.memo.insert(province, name.clone());
        name
    }

    fn localised(&self, key: &str) -> Result<Option<String>, String> {
        self.names.get(key).map(|name| name.filter(|name| !name.is_empty()))
    }

    fn resolve(&self, at: &Hour<'_>, holders: &Holders, designs: &Designs, province: u32) -> TextValue {
        let (provinces, renames, states) = (at.input(self.first), at.input(self.first + 1), at.input(self.first + 2));
        let Some(row) = found(&provinces, u128::from(province)) else {
            return not_recorded(&if provinces.complete() { format!("Not in this recording: province {province} at this hour") } else { provinces.refusal(TableId::Provinces) });
        };
        let state = provinces.number(self.state, row).and_then(|state| u32::try_from(state).ok()).unwrap_or(0);
        match found(&renames, u128::from(province)) {
            Some(row) => {
                if let Some(raw) = renames.text(self.rename, row).filter(|raw| !raw.is_empty()) {
                    let Ok(raw) = std::str::from_utf8(raw) else {
                        return not_recorded("The province's recorded name is not text");
                    };
                    return match self.localised(raw) {
                        Ok(Some(name)) => text(name.as_bytes(), NOT_LOCALISED),
                        Ok(None) => partial(raw, NOT_LOCALISED),
                        Err(why) => partial(raw, &why),
                    };
                }
            }
            None if !renames.complete() => return not_recorded(&renames.refusal(TableId::ProvinceNames)),
            None => {}
        }
        let state_row = (state != 0).then(|| found(&states, u128::from(state))).flatten();
        let tag = state_row
            .and_then(|row| states.number(self.owner, row))
            .and_then(|raw| u32::try_from(raw).ok())
            .filter(|&raw| raw != 0)
            .and_then(|raw| designs.slot(at, raw).ok())
            .and_then(|slot| match holders.holding().holder(slot) {
                Some(Holder::One { tag, .. }) => Some(tag.to_string()),
                _ => None,
            });
        for key in victory_point_keys(province, tag.as_deref()) {
            if let Ok(Some(name)) = self.localised(&key) {
                return text(name.as_bytes(), NOT_LOCALISED);
            }
        }
        if state == 0 {
            return not_recorded(NO_STATE);
        }
        let Some(row) = state_row else {
            return not_recorded(&if states.complete() { format!("Not in this recording: state {state} at this hour") } else { states.refusal(TableId::States) });
        };
        let custom = [states.text(self.custom, row), states.text(self.owner_name, row)].into_iter().flatten().find(|name| !name.is_empty());
        if let Some(name) = custom {
            return text(name, STATE_NOT_TEXT);
        }
        match self.definitions.state(state) {
            Ok(Some(definition)) => match definition.name_key {
                Ok(key) => match self.names.text(&key) {
                    TextValue::Known(name) => TextValue::Known(name),
                    TextValue::Pending(reason) => TextValue::Pending(reason),
                    TextValue::Partial { reason, .. } | TextValue::NotRecorded(reason) | TextValue::NotApplicable(reason) => TextValue::NotRecorded(reason),
                },
                Err(why) => not_recorded(&why),
            },
            Ok(None) => not_recorded(&format!("State {state} is absent from the recording's content definitions")),
            Err(why) => not_recorded(&why),
        }
    }
}
