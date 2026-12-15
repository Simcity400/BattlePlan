use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::fold::{self, Dataset, Fold, Hour, Input, Seed, Stored};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, NAME, Names, PAINT, Shape, Shown, State};
use replay_data::rows::TableId;
use widget_data::model::{Cell, Column, Paint, RowKey};
use widget_data::{Text, TextValue};

pub const NONE: u32 = 0;
pub const UNREAD: u32 = u32::MAX;
const FALLBACK: u32 = 0x8000_0000;

pub const TOKEN: ColumnSpec = ColumnSpec::new("token", CellKind::Text, "The autonomy level's id as the game spells it").label("Level ID");

pub static AUTONOMY_TIERS: Descriptor = Descriptor {
    name: "diplomacy.autonomy-tiers",
    version: 1,
    title: "Autonomy levels by number",
    shape: Shape::Table,
    key: "#{part} for every autonomy level the recording's content defines, part being 1 + its place in the game's order of levels by freedom level, and for every level Autonomy holds at the hour that the content does not define, part being a high-bit hash of its id",
    columns: &[NAME, PAINT, TOKEN],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "A level the recording's localisation holds no text for is named by its id; while the recording's autonomy definitions cannot be read the table lists only the levels Autonomy holds at the hour, numbered by hash, and while Autonomy is not complete it lists only the defined levels",
};

pub static DATASET: Dataset = Dataset {
    descriptor: &AUTONOMY_TIERS,
    inputs: &[Input { table: TableId::Autonomy, columns: &["state"], keyed: false }],
    stored: Stored::Chain,
    seed: Seed::Hour,
    series: false,
    open: |_, facts| Box::new(AutonomyTiers::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions))),
};

fn hashed(token: &str) -> u32 {
    let mut hash: u32 = 0x811C_9DC5;
    for &byte in token.as_bytes() {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    FALLBACK | (hash & !FALLBACK & !1)
}

fn placed(definitions: &Definitions, token: &str) -> Option<u32> {
    let tiers = definitions.autonomy_tiers().ok()?;
    let at = tiers.iter().position(|tier| tier == token)?;
    u32::try_from(at).ok().and_then(|at| at.checked_add(1)).filter(|&part| part < FALLBACK)
}

pub fn tier_part(definitions: &Definitions, token: &str) -> u32 {
    placed(definitions, token).unwrap_or_else(|| hashed(token))
}

pub fn row_key(part: u32) -> RowKey {
    RowKey::new(format!("#{part}"))
}

fn paint(part: u32) -> Paint {
    if part < FALLBACK {
        Paint::Series(u8::try_from(part.saturating_sub(1)).unwrap_or(u8::MAX))
    } else {
        Paint::Series(u8::try_from(16 + part % 16).unwrap_or(0))
    }
}

pub fn columns() -> Vec<Column> {
    AUTONOMY_TIERS.columns.iter().map(|c| Column::new(c.key, c.label)).collect()
}

pub struct AutonomyTiers {
    shown: Shown<u64>,
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    state: usize,
    keys: BTreeSet<u64>,
    seeded: bool,
}

impl AutonomyTiers {
    fn new(names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        Self { shown: Shown::new(columns()), names, definitions, state: fold::column(TableId::Autonomy, "state"), keys: BTreeSet::new(), seeded: false }
    }
}

impl Fold for AutonomyTiers {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.input(0);
        if self.seeded && held.quiet() && !held.whole && !held.moved {
            return;
        }
        self.seeded = true;
        self.shown.refuse(None);
        let mut tiers: BTreeMap<u32, String> = BTreeMap::new();
        if let Ok(defined) = self.definitions.autonomy_tiers() {
            for token in defined.iter() {
                tiers.entry(tier_part(&self.definitions, token)).or_insert_with(|| token.clone());
            }
        }
        if held.complete() {
            for (row, _) in held.rows() {
                let Some(token) = held.text(self.state, row).and_then(|raw| std::str::from_utf8(raw).ok()).filter(|token| !token.trim().is_empty()) else { continue };
                tiers.entry(tier_part(&self.definitions, token)).or_insert_with(|| token.to_owned());
            }
        }
        let next: BTreeSet<u64> = tiers.keys().map(|&part| u64::from(part)).collect();
        for &gone in self.keys.difference(&next) {
            self.shown.remove(gone);
        }
        for (part, token) in tiers {
            let id = Text::new(token.as_str()).map_or_else(|_| TextValue::NotRecorded(dataset::rows::reason("This level's id was not recorded")), TextValue::Known);
            self.shown.set(u64::from(part), row_key(part), vec![Cell::Text(self.names.text(&token)), Cell::Paint(paint(part)), Cell::Text(id)]);
        }
        self.keys = next;
    }

    fn gap(&mut self, why: &str) {
        self.shown.clear();
        self.keys.clear();
        self.seeded = false;
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.shown.take_changed(out)
    }

    fn settle(&mut self) -> bool {
        self.shown.settle()
    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take_day(out)
    }

    fn settle_day(&mut self) {
        self.shown.settle_day();
    }

    fn fault(&self) -> Option<&str> {
        self.shown.fault()
    }

    fn shown(&self) -> &State {
        self.shown.shown()
    }

    fn shown_view(&self) -> dataset::ShownView<'_> {
        self.shown.view()
    }

    fn state(&self) -> Arc<State> {
        self.shown.state()
    }
}
