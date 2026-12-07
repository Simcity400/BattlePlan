use std::collections::HashMap;
use std::sync::Arc;

use dataset::definitions::{Definitions, ProvinceNameQuery};
use dataset::designs::Designs;
use dataset::fold::{self, Holder, Holders, Hour, In, Input};
use dataset::rows::reason;
use dataset::Names;
use replay_data::rows::TableId;
use widget_data::TextValue;

pub const INPUTS: [Input; 3] = [
    Input { table: TableId::Provinces, columns: &["state"], keyed: true },
    Input { table: TableId::ProvinceNames, columns: &["name"], keyed: true },
    Input { table: TableId::States, columns: &["owner", "custom_name", "owner_name"], keyed: true },
];

pub struct Places {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    first: usize,
    state: usize,
    rename: usize,
    owner: usize,
    custom: usize,
    owner_name: usize,
    memo: HashMap<u32, (Option<u32>, TextValue)>,
    by_state: HashMap<u32, Vec<u32>>,
}

fn found(input: &In<'_>, key: u128) -> Option<u32> {
    input.find(key).filter(|&row| input.witnessed(row))
}

fn not_recorded(why: &str) -> TextValue {
    TextValue::NotRecorded(reason(why))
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
            by_state: HashMap::new(),
        }
    }

    pub fn changed(&self, at: &Hour<'_>) -> bool {
        (self.first..self.first + INPUTS.len()).any(|input| {
            let input = at.input(input);
            input.whole || input.moved || !input.quiet()
        })
    }

    pub fn invalidate(&mut self, at: &Hour<'_>) -> bool {
        if self.memo.is_empty() {
            return false;
        }
        let (provinces, renames, states) = (at.input(self.first), at.input(self.first + 1), at.input(self.first + 2));
        if provinces.whole || provinces.moved || renames.whole || renames.moved || states.whole || states.moved {
            self.forget();
            return true;
        }
        let mut stale = Vec::new();
        if !provinces.quiet() {
            for (_, key) in provinces.deleted().iter().copied().chain(provinces.touched()) {
                let p = key as u32;
                if self.memo.contains_key(&p) {
                    stale.push(p);
                }
            }
        }
        if !renames.quiet() {
            for (_, key) in renames.deleted().iter().copied().chain(renames.touched()) {
                let p = key as u32;
                if self.memo.contains_key(&p) {
                    stale.push(p);
                }
            }
        }
        if !states.quiet() {
            for (_, key) in states.deleted().iter().copied().chain(states.touched()) {
                let s = key as u32;
                if let Some(list) = self.by_state.get(&s) {
                    stale.extend(list.iter().copied());
                }
            }
        }
        if stale.is_empty() {
            return false;
        }
        for p in stale {
            if let Some((Some(s), _)) = self.memo.remove(&p)
                && let Some(list) = self.by_state.get_mut(&s)
            {
                list.retain(|&x| x != p);
                if list.is_empty() {
                    self.by_state.remove(&s);
                }
            }
        }
        true
    }

    pub fn forget(&mut self) {
        self.memo.clear();
        self.by_state.clear();
    }

    pub fn port(&mut self, at: &Hour<'_>, holders: &Holders, designs: &Designs, province: u32) -> TextValue {
        if let Some((_, name)) = self.memo.get(&province) {
            return name.clone();
        }
        let (state, name) = self.resolve(at, holders, designs, province);
        if let Some(s) = state {
            self.by_state.entry(s).or_default().push(province);
        }
        self.memo.insert(province, (state, name.clone()));
        name
    }

    fn resolve(&self, at: &Hour<'_>, holders: &Holders, designs: &Designs, province: u32) -> (Option<u32>, TextValue) {
        let (provinces, renames, states) = (at.input(self.first), at.input(self.first + 1), at.input(self.first + 2));
        let rename = match found(&renames, u128::from(province)) {
            Some(row) => renames.text(self.rename, row).filter(|raw| !raw.is_empty()),
            None if !renames.complete() => return (None, not_recorded(&renames.refusal(TableId::ProvinceNames))),
            None => None,
        };
        let state = found(&provinces, u128::from(province))
            .and_then(|row| provinces.number(self.state, row))
            .and_then(|state| u32::try_from(state).ok())
            .filter(|&state| state != 0);
        let state_row = state.and_then(|s| found(&states, u128::from(s)));
        let tag = state_row
            .and_then(|row| states.number(self.owner, row))
            .and_then(|raw| u32::try_from(raw).ok())
            .filter(|&raw| raw != 0)
            .and_then(|raw| designs.slot(at, raw).ok())
            .and_then(|slot| match holders.holding().holder(slot) {
                Some(Holder::One { tag, .. }) => Some(tag.to_string()),
                _ => None,
            });
        let state_custom = state_row.and_then(|row| states.text(self.custom, row));
        let state_owner = state_row.and_then(|row| states.text(self.owner_name, row));
        let provinces_refusal = (!provinces.complete()).then(|| provinces.refusal(TableId::Provinces));
        (
            state,
            dataset::definitions::province_name(
                ProvinceNameQuery {
                    province,
                    rename,
                    vp_tag: tag.as_deref(),
                    state,
                    state_custom,
                    state_owner,
                    provinces_refusal: provinces_refusal.as_deref(),
                },
                &self.names,
                &self.definitions,
            ),
        )
    }
}
