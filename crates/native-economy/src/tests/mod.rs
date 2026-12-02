mod inventory;
mod ledger;
mod lend_lease;
mod contracts;
mod requests;
mod resources;
mod trade;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use dataset::testing::holder;
use dataset::{Dataset, Facts, Fold, Hour, Identities, Identity, Instance, Names, Registration, State};
use replay_data::rows::{CountryAppearanceRow, CountryLinkRow, LexicalTokenRow, MarketEquipment, MarketPool, SharedMarketPool, TagHolderRow, TagNameRow, VariantDefinitionRow};
use widget_core::model::{Cell, Paint, RowKey};
use widget_core::{Text, TextValue, Value};

static CAPTURED: Mutex<Vec<(i32, State)>> = Mutex::new(Vec::new());
static RUN: Mutex<()> = Mutex::new(());
static TARGET: Mutex<Option<fn(&Instance, &Facts) -> Box<dyn Fold>>> = Mutex::new(None);

struct Spy {
    inner: Box<dyn Fold>,
    hour: Option<i32>,
}

impl Fold for Spy {
    fn hour(&mut self, at: &Hour<'_>) {
        self.inner.hour(at);
        self.hour = Some(at.hour);
    }

    fn gap(&mut self, reason: &str) {
        self.inner.gap(reason);
    }

    fn gap_at(&mut self, hour: i32, reason: &str) {
        self.inner.gap_at(hour, reason);
        self.hour = Some(hour);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        let changed = self.inner.take(out);
        if let Some(hour) = self.hour.take() {
            CAPTURED.lock().unwrap_or_else(PoisonError::into_inner).push((hour, self.inner.shown().clone()));
        }
        changed
    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.inner.take_day(out)
    }

    fn fault(&self) -> Option<&str> {
        self.inner.fault()
    }

    fn shown(&self) -> &State {
        self.inner.shown()
    }
}

fn open_spy(instance: &Instance, facts: &Facts) -> Box<dyn Fold> {
    let open = TARGET.lock().unwrap_or_else(PoisonError::into_inner).expect("a dataset to spy on");
    Box::new(Spy { inner: open(instance, facts), hour: None })
}

pub fn states(campaign: &dataset::testing::Campaign, dataset: &'static Dataset) -> BTreeMap<i32, State> {
    let _run = RUN.lock().unwrap_or_else(PoisonError::into_inner);
    CAPTURED.lock().unwrap_or_else(PoisonError::into_inner).clear();
    *TARGET.lock().unwrap_or_else(PoisonError::into_inner) = Some(dataset.open);
    let spy: &'static Dataset = Box::leak(Box::new(Dataset { descriptor: dataset.descriptor, inputs: dataset.inputs, stored: dataset.stored, seed: dataset.seed, series: dataset.series, open: open_spy }));
    let instance = dataset.descriptor.instance(dataset.descriptor.defaults());
    let _ = bake::testing::stored_digest(campaign, Registration::Chain(spy), &instance, &[]);
    *TARGET.lock().unwrap_or_else(PoisonError::into_inner) = None;
    std::mem::take(&mut *CAPTURED.lock().unwrap_or_else(PoisonError::into_inner)).into_iter().collect()
}

pub fn at(states: &BTreeMap<i32, State>, hour: u32) -> &State {
    &states[&i32::try_from(hour).unwrap()]
}

pub fn facts() -> Facts {
    let mut identities = Identities::default();
    identities.known(0, 1_000);
    for (tag, name, index) in [("KRR", "Korr Republic", 0), ("MNN", "Menn Directorate", 1), ("PQQ", "Peqq Freeholds", 2), ("QRR", "Qorr Commonwealth", 3)] {
        identities.push(tag, 0, Identity { name: TextValue::Known(Text::new(name).unwrap()), paint: Paint::Series(index), art: Some(dataset::art::flag([tag], tag)) });
    }
    let mut names = Names::default();
    names.insert("zq_rifle_kit", "Zeqq rifle kit");
    names.insert("KRR_zq_rifle_kit", "Korr pattern rifle");
    names.insert("zq_field_gun", "Zeqq field gun");
    Facts { identities: Arc::new(identities), names: Arc::new(names), ..Facts::default() }
}

pub const KRR: u32 = 100;
pub const MNN: u32 = 101;
pub const PQQ: u32 = 102;
pub const UNLINKED: u32 = 999;
pub const HANDOVER: u32 = 15;

pub fn tag_names() -> Vec<TagNameRow> {
    ["KRR", "MNN", "PQQ", "QRR"].iter().zip(0..).map(|(tag, number)| TagNameRow { number, tag: tag.as_bytes().to_vec() }).collect()
}

pub fn holders(hour: u32) -> Vec<TagHolderRow> {
    let second = if hour >= HANDOVER { holder("QRR", 3, 1, MNN) } else { holder("MNN", 1, 1, MNN) };
    vec![holder("KRR", 0, 0, KRR), second, holder("PQQ", 2, 2, PQQ)]
}

pub fn links() -> Vec<CountryLinkRow> {
    [(KRR, 0), (MNN, 1), (PQQ, 2)].map(|(id, canonical_slot)| CountryLinkRow { id, canonical_slot }).to_vec()
}

pub fn lexical() -> Vec<LexicalTokenRow> {
    vec![LexicalTokenRow { token: 7, literal: b"zq_rifle_kit".to_vec() }, LexicalTokenRow { token: 8, literal: b"zq_field_gun".to_vec() }]
}

pub fn appearance() -> Vec<CountryAppearanceRow> {
    vec![CountryAppearanceRow { country: KRR, ..Default::default() }, CountryAppearanceRow { country: MNN, name_tag: b"KRR".to_vec(), ..Default::default() }]
}

pub const SUFFIXED: u64 = 1001;
pub const OWN_NAME: u64 = 1002;
pub const ORIGIN: u64 = 1003;
pub const NO_TOKEN: u64 = 1004;
pub const UNDEFINED: u64 = 1005;
pub const ORIGINAL_TAG: u64 = 1006;
pub const NO_APPEARANCE: u64 = 1007;
pub const RENAMED: u32 = 6;

pub fn variants(hour: u32) -> Vec<VariantDefinitionRow> {
    let own = if hour >= RENAMED { "Lancer II" } else { "Lancer" };
    vec![
        VariantDefinitionRow { id: SUFFIXED, equipment_token: 7, creator_link: KRR, append_variant_name: 1, variant_name: b"Mk 2".to_vec(), icon_active: 1, icon_kind: 0, icon: b"GFX_zq_rifle".to_vec(), ..Default::default() },
        VariantDefinitionRow { id: OWN_NAME, equipment_token: 7, creator_link: KRR, display_name: own.as_bytes().to_vec(), icon_active: 1, icon_kind: 1, icon: b".".to_vec(), ..Default::default() },
        VariantDefinitionRow { id: ORIGIN, equipment_token: 8, creator_link: KRR, origin_link: PQQ, icon_active: 0, ..Default::default() },
        VariantDefinitionRow { id: NO_TOKEN, equipment_token: 9, creator_link: KRR, icon_active: 0, ..Default::default() },
        VariantDefinitionRow { id: ORIGINAL_TAG, equipment_token: 7, creator_link: MNN, icon_active: 0, ..Default::default() },
        VariantDefinitionRow { id: NO_APPEARANCE, equipment_token: 7, creator_link: PQQ, icon_active: 0, ..Default::default() },
    ]
}

pub fn pool(items: &[(u64, i64)]) -> SharedMarketPool {
    MarketPool { allow_zero: false, items: items.iter().map(|&(variant, amount_raw)| MarketEquipment { variant, amount_raw }).collect() }.into()
}

pub fn row(state: &State, key: &str) -> usize {
    state.table.position(&RowKey::from(key)).unwrap_or_else(|| panic!("no row {key} in {:?}", state.table.rows().iter().map(|r| r.key.as_str()).collect::<Vec<_>>()))
}

pub fn cell<'a>(state: &'a State, key: &str, column: &str) -> &'a Cell {
    state.table.cell(row(state, key), state.table.column(column).unwrap_or_else(|| panic!("no column {column}")))
}

pub fn known(text: &str) -> Cell {
    Cell::Text(TextValue::Known(Text::new(text).unwrap()))
}

pub fn value(raw: i64, scale: u8) -> Cell {
    Cell::Value(Value::known(widget_core::Fixed::from_i64(raw, scale).unwrap()))
}

pub fn says(cell: &Cell, part: &str) -> bool {
    let why = match cell {
        Cell::Text(TextValue::NotRecorded(why) | TextValue::NotApplicable(why) | TextValue::Partial { reason: why, .. }) => why,
        Cell::Value(Value::NotRecorded(why) | Value::NotApplicable(why) | Value::Partial { reason: why, .. }) => why,
        _ => return false,
    };
    why.as_str().contains(part)
}
