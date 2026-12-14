use std::collections::HashMap;
use std::sync::Arc;

use dataset::definitions;
use dataset::fold::{self, Dataset, Fold, Hour, In, Input, Seed, Stored};
use dataset::modifier_values::{self, Line, ModifierBook, Tone, tone_text};
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown, State};
use replay_data::rows::{AdvisorModifierCache, TableId};
use widget_data::model::{Cell, Column, RowKey};
use widget_data::{Fixed, Format, TextValue, Value};

pub const CHARACTER: ColumnSpec = ColumnSpec::new("character", CellKind::Value, "The character id holding the role, as Characters and land.leader-career's character key it");
pub const ROLE: ColumnSpec = ColumnSpec::new("role", CellKind::Value, "The role's ordinal among the character's advisor roles (AdvisorRoles.ordinal)");
pub const ROLE_KEY: ColumnSpec = ColumnSpec::new("role-key", CellKind::Text, "The role's key as the game stores it (AdvisorRoles.key)");
pub const IDEA: ColumnSpec = ColumnSpec::new("idea", CellKind::Text, "The idea token the role is hired as (AdvisorRoles.idea), as politics.active-ideas keys the seat");
pub const SLOT: ColumnSpec = ColumnSpec::new("slot", CellKind::Text, "The advisor slot the role fills (AdvisorRoles.slot), such as army_chief or high_command").label("Slot");
pub const ORDER: ColumnSpec = ColumnSpec::new("order", CellKind::Value, "The line's place in the game's advisor tooltip, from 0");

pub const COLUMNS: [ColumnSpec; 10] = [CHARACTER, ROLE, ROLE_KEY, IDEA, SLOT, modifier_values::NAME, modifier_values::VALUE, modifier_values::TEXT, modifier_values::TONE, ORDER];

pub static ADVISOR_MODIFIERS: Descriptor = Descriptor {
    name: "politics.advisor-modifiers",
    version: 1,
    title: "Advisor role modifiers",
    shape: Shape::Table,
    key: "One row per line the game lists for an advisor role, keyed <character>/<role>/<order>: each modifier of the role's recorded modifier cache in the game's order, then its tooltip lines",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while AdvisorRoles or the game's modifier definitions are not complete; a role whose modifier cache or tooltip keys were not recorded is one row naming why; a modifier without a recorded definition is not recorded, naming why",
};

const ROLE_FIELDS: [&str; 5] = ["key", "idea", "slot", "modifier_cache", "tooltip_keys"];

pub static DATASET: Dataset = Dataset {
    descriptor: &ADVISOR_MODIFIERS,
    inputs: &[
        Input { table: TableId::AdvisorRoles, columns: &ROLE_FIELDS, keyed: true },
        modifier_values::DEFINITIONS,
        definitions::LEXICON,
        modifier_values::FEATURES,
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| Box::new(AdvisorModifiers::new(Arc::clone(&facts.names))),
};

fn integer(value: i64) -> Value {
    Value::known(Fixed::integer(i128::from(value)))
}

fn text_of(bytes: Option<&[u8]>) -> TextValue {
    let text = bytes.map(|bytes| String::from_utf8_lossy(bytes.split(|b| *b == 0).next().unwrap_or_default()).into_owned());
    TextValue::from_option(text.as_deref(), reason("The role recorded no text here"))
}

fn missing_line(why: &str) -> Line {
    Line { order: 0, name: TextValue::NotRecorded(reason(why)), value: Value::NotRecorded(reason(why)), text: TextValue::NotRecorded(reason(why)), tone: tone_text(Tone::Neutral) }
}

pub struct AdvisorModifiers {
    names: Arc<Names>,
    book: ModifierBook,
    shown: Shown<(u32, u32, u32)>,
    listed: HashMap<(u32, u32), u32>,
    fields: [usize; 5],
    refused: bool,
}

impl AdvisorModifiers {
    fn new(names: Arc<Names>) -> Self {
        let columns = COLUMNS
            .iter()
            .map(|c| match c.kind {
                CellKind::Value if c.key != modifier_values::VALUE.key => Column::new(c.key, c.label).format(Format::Integer),
                _ => Column::new(c.key, c.label),
            })
            .collect();
        Self {
            names,
            book: ModifierBook::default(),
            shown: Shown::new(columns),
            listed: HashMap::new(),
            fields: ROLE_FIELDS.map(|field| fold::column(TableId::AdvisorRoles, field)),
            refused: false,
        }
    }

    fn drop_role(&mut self, role: (u32, u32)) {
        for order in 0..self.listed.remove(&role).unwrap_or(0) {
            self.shown.remove((role.0, role.1, order));
        }
    }

    fn lines(&self, roles: &In<'_>, slot: u32) -> Vec<Line> {
        let cache = match roles.opaque::<Option<AdvisorModifierCache>>(self.fields[3], slot) {
            None => return vec![missing_line("The role's modifier cache was not recorded")],
            Some(Err(_)) => return vec![missing_line("This role's effects could not be read from the recording")],
            Some(Ok(None)) => return vec![missing_line("The game held no modifier cache for the role when it was read")],
            Some(Ok(Some(cache))) => cache,
        };
        let tooltips = match roles.opaque::<Option<Vec<Vec<u8>>>>(self.fields[4], slot) {
            None => return vec![missing_line("This role's effects were not recorded")],
            Some(Err(_)) => return vec![missing_line("This role's effects could not be read from the recording")],
            Some(Ok(None)) => return vec![missing_line("The game held no effects for this role when it was read")],
            Some(Ok(Some(keys))) => keys,
        };
        let mut lines: Vec<Line> = cache.entries.iter().filter_map(|entry| self.book.cached(&self.names, entry.definition, entry.value)).collect();
        for key in tooltips {
            let key = String::from_utf8_lossy(key.split(|b| *b == 0).next().unwrap_or_default()).into_owned();
            if key.is_empty() {
                continue;
            }
            lines.push(Line { order: 0, name: self.names.text(&key), value: Value::NotApplicable(reason("A tooltip line carries no value")), text: TextValue::NotApplicable(reason("A tooltip line carries no value")), tone: tone_text(Tone::Neutral) });
        }
        lines
    }

    fn write_role(&mut self, roles: &In<'_>, slot: u32, key: u128) {
        let role = ((key >> 32) as u32, key as u32);
        self.drop_role(role);
        let lines = self.lines(roles, slot);
        let head = [
            Cell::Value(integer(i64::from(role.0))),
            Cell::Value(integer(i64::from(role.1))),
            Cell::Text(text_of(roles.text(self.fields[0], slot))),
            Cell::Text(text_of(roles.text(self.fields[1], slot))),
            Cell::Text(text_of(roles.text(self.fields[2], slot))),
        ];
        let count = u32::try_from(lines.len()).unwrap_or(u32::MAX);
        for (order, line) in (0_u32..).zip(lines) {
            let mut row = head.to_vec();
            row.extend(line.cells());
            row.push(Cell::Value(integer(i64::from(order))));
            self.shown.set((role.0, role.1, order), RowKey::new(format!("{}/{}/{order}", role.0, role.1)), row);
        }
        if count > 0 {
            self.listed.insert(role, count);
        }
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        self.shown.clear();
        self.listed.clear();
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.refused = true;
    }
}

impl Fold for AdvisorModifiers {
    fn hour(&mut self, at: &Hour<'_>) {
        let (roles, definitions, tokens, features) = (at.input(0), at.input(1), at.input(2), at.input(3));
        let restated = self.book.hour(&definitions, &tokens, &features);
        let why = self
            .book
            .refusal()
            .map(str::to_owned)
            .or_else(|| ((!roles.complete()).then(|| roles.refused("Advisor roles are"))).map(String::from));
        if let Some(why) = why {
            if !self.refused || restated || roles.moved {
                self.refuse(&why);
            }
            self.shown.populate(Population::default());
            return;
        }
        if self.refused || restated || roles.whole || roles.moved {
            self.shown.clear();
            self.listed.clear();
            self.shown.refuse(None);
            self.refused = false;
            for (slot, key) in roles.rows() {
                self.write_role(&roles, slot, key);
            }
        } else {
            for &(_, key) in roles.deleted() {
                self.drop_role(((key >> 32) as u32, key as u32));
            }
            for (slot, key) in roles.touched() {
                self.write_role(&roles, slot, key);
            }
        }
        self.shown.populate(Population::default());
    }

    fn gap(&mut self, why: &str) {
        self.book.forget();
        self.refuse(why);
        self.shown.populate(Population::default());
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

