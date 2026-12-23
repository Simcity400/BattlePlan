use std::collections::BTreeMap;
use std::sync::Arc;

use scene_style::Density;
use widget_data::value::Direction;

use super::model::{BarsMode, Kind, Ranks, TableCell, TableModel, Visibility, Who};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ColumnChoice {
    pub shown: Option<bool>,
    pub names: Option<bool>,
    pub width: Option<u16>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Choices {
    pub density: Option<Density>,
    pub bars: Option<BarsMode>,
    pub rank: Option<bool>,
    pub order: Arc<[Arc<str>]>,
    pub columns: Arc<BTreeMap<Arc<str>, ColumnChoice>>,
    pub inherited: Inherited,
    pub opened: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Inherited {
    pub density: Option<Density>,
    pub bars: Option<BarsMode>,
    pub rank: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Saved {
    pub choices: Arc<Choices>,
    pub sort: Option<(Arc<str>, Direction)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Arranged {
    pub key: Arc<str>,
    pub label: Arc<str>,
    pub shown: bool,
    pub locked: bool,
    pub optional: bool,
    pub names: Option<bool>,
    pub cramped: bool,
    pub none: bool,
    pub unrecorded: bool,
}

impl Choices {
    pub fn density(&self, model: &TableModel) -> Density {
        self.density.unwrap_or_else(|| self.default_density(model))
    }

    pub(crate) fn default_density(&self, model: &TableModel) -> Density {
        self.inherited.density.unwrap_or(model.spec().density)
    }

    pub fn bars(&self, model: &TableModel) -> BarsMode {
        self.bars.unwrap_or_else(|| self.default_bars(model))
    }

    pub(crate) fn default_bars(&self, model: &TableModel) -> BarsMode {
        self.inherited.bars.unwrap_or(model.spec().bars)
    }

    pub(crate) fn default_ranks(&self, model: &TableModel) -> Ranks {
        Choices { rank: None, ..self.clone() }.ranks(model)
    }

    pub fn ranks(&self, model: &TableModel) -> Ranks {
        match (self.rank.or(self.inherited.rank), model.spec().ranks) {
            (None, ranks) | (_, ranks @ Ranks::Off) => ranks,
            (Some(true), _) => Ranks::Markers,
            (Some(false), _) => Ranks::On,
        }
    }

    pub fn column(&self, key: &str) -> ColumnChoice {
        self.columns.get(key).copied().unwrap_or_default()
    }

    pub fn width(&self, key: &str) -> Option<f32> {
        self.column(key).width.map(f32::from)
    }

    pub fn widths_set(&self) -> bool {
        self.columns.values().any(|c| c.width.is_some())
    }

    pub fn ordered(&self, model: &TableModel) -> Vec<usize> {
        let mut columns: Vec<usize> = (1..model.columns().len()).filter(|&c| model.look(c).visibility != Visibility::Hidden).collect();
        if self.order.is_empty() {
            return columns;
        }
        let place = |c: &usize| self.order.iter().position(|k| *k == model.columns()[*c].key).unwrap_or(usize::MAX);
        columns.sort_by_key(|c| (place(c), *c));
        columns
    }

    pub fn shown(&self, model: &TableModel, column: usize, first: bool) -> bool {
        let look = model.look(column);
        let default = match look.visibility {
            Visibility::Default => true,
            Visibility::Expanded => self.opened,
            Visibility::Manual | Visibility::Hidden => false,
        };
        first || !look.hideable || self.column(&model.columns()[column].key).shown.unwrap_or(default)
    }

    pub fn visible(&self, model: &TableModel) -> Vec<usize> {
        let ordered = self.ordered(model);
        let first = ordered.first().copied();
        ordered.into_iter().filter(|&c| self.shown(model, c, Some(c) == first)).collect()
    }

    pub fn names(&self, model: &TableModel, column: usize) -> bool {
        self.column(&model.columns()[column].key).names.unwrap_or(model.look(column).names || (self.opened && model.look(column).kind == Kind::Flags))
    }

    pub fn named(model: &TableModel, column: usize) -> bool {
        match model.look(column).kind {
            Kind::Flags => true,
            Kind::Who => country_column(model) == Some(column),
            _ => false,
        }
    }

    pub fn arranged(&self, model: &TableModel) -> Vec<Arranged> {
        let ordered = self.ordered(model);
        let first = ordered.first().copied();
        ordered
            .into_iter()
            .map(|c| {
                let column = &model.columns()[c];
                let locked = Some(c) == first || !model.look(c).hideable;
                let optional = model.look(c).visibility.optional() && !locked;
                Arranged { key: column.key.clone(), label: column.label.clone(), shown: self.shown(model, c, Some(c) == first), locked, optional, names: Self::named(model, c).then(|| self.names(model, c)), cramped: false, none: false, unrecorded: false }
            })
            .collect()
    }

    pub fn order_changed(&self, model: &TableModel) -> bool {
        let base = Choices { opened: self.opened, ..Choices::default() };
        let keys = |ch: &Choices| ch.ordered(model).into_iter().map(|c| model.columns()[c].key.clone()).collect::<Vec<_>>();
        keys(self) != keys(&base) || self.arranged(model).iter().zip(base.arranged(model)).any(|(a, b)| a.shown != b.shown || a.names != b.names)
    }

    pub fn reset_order(&self) -> Choices {
        let columns = self.columns.iter().filter_map(|(k, c)| {
            let kept = ColumnChoice { shown: None, names: None, width: c.width };
            (kept != ColumnChoice::default()).then(|| (k.clone(), kept))
        });
        Choices { order: Arc::from([]), columns: Arc::new(columns.collect()), ..self.clone() }
    }

    pub fn fitted(&self) -> Choices {
        let columns = self.columns.iter().filter_map(|(k, c)| {
            let kept = ColumnChoice { width: None, ..*c };
            (kept != ColumnChoice::default()).then(|| (k.clone(), kept))
        });
        Choices { columns: Arc::new(columns.collect()), ..self.clone() }
    }

    pub fn with_column(&self, key: &Arc<str>, change: impl FnOnce(&mut ColumnChoice)) -> Choices {
        let mut columns = (*self.columns).clone();
        let mut own = columns.get(key).copied().unwrap_or_default();
        change(&mut own);
        if own == ColumnChoice::default() {
            columns.remove(key);
        } else {
            columns.insert(key.clone(), own);
        }
        Choices { columns: Arc::new(columns), ..self.clone() }
    }

    pub fn shown_as(&self, key: &Arc<str>, shown: bool, optional: bool) -> Choices {
        self.with_column(key, |c| c.shown = if optional { Some(shown) } else { (!shown).then_some(false) })
    }

    pub fn kept(&self, model: &TableModel, column: usize) -> bool {
        model.look(column).hideable && self.column(&model.columns()[column].key).shown == Some(true)
    }

    pub(crate) fn kept_as(&self, key: &Arc<str>) -> Choices {
        self.with_column(key, |c| c.shown = Some(true))
    }

    pub fn named_as(&self, key: &Arc<str>, names: bool) -> Choices {
        self.with_column(key, |c| c.names = Some(names))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Menu {
    pub saved: Saved,
    pub density: Density,
    pub bars: BarsMode,
    pub rank: bool,
    pub defaults: (Density, BarsMode, bool),
    pub ranked: bool,
    pub heads: bool,
    pub bars_offered: bool,
    pub columns: Vec<Arranged>,
    pub widths_set: bool,
    pub order_changed: bool,
    pub counts: Arc<[(Arc<str>, u64)]>,
    default_order: Vec<Arc<str>>,
}

impl Menu {
    pub fn from_saved(model: &TableModel, saved: Saved) -> Menu {
        let choices = Arc::clone(&saved.choices);
        let keys = |ordered: Vec<usize>| ordered.into_iter().map(|c| model.columns()[c].key.clone()).collect();
        Menu {
            saved,
            density: choices.density(model),
            bars: choices.bars(model),
            rank: choices.ranks(model) == Ranks::Markers,
            defaults: (choices.default_density(model), choices.default_bars(model), choices.default_ranks(model) == Ranks::Markers),
            ranked: model.spec().ranks != Ranks::Off,
            heads: model.spec().head,
            bars_offered: (1..model.columns().len()).any(|c| model.look(c).bars && model.look(c).visibility != Visibility::Hidden),
            columns: choices.arranged(model),
            widths_set: choices.widths_set(),
            order_changed: choices.order_changed(model),
            counts: Arc::clone(&model.spec().counts),
            default_order: keys(Choices::default().ordered(model)),
        }
    }

    pub fn with(&self, choices: Choices) -> Saved {
        Saved { choices: Arc::new(choices), sort: self.saved.sort.clone() }
    }

    pub fn count(&self, option: &str) -> Option<u64> {
        self.counts.iter().find(|(key, _)| &**key == option).map(|&(_, n)| n)
    }

    pub fn choices(&self) -> &Choices {
        &self.saved.choices
    }

    pub fn moved(&self, key: &str, by: isize) -> Choices {
        let Some(at) = self.columns.iter().position(|c| &*c.key == key) else { return self.choices().clone() };
        self.placed(key, at.saturating_add_signed(by))
    }

    pub fn kept(&self, key: &Arc<str>) -> Choices {
        self.choices().kept_as(key)
    }

    pub fn shown(&self, key: &Arc<str>, shown: bool) -> Choices {
        let optional = self.columns.iter().any(|c| c.key == *key && c.optional);
        self.choices().shown_as(key, shown, optional)
    }

    pub fn placed(&self, key: &str, to: usize) -> Choices {
        let mut keys: Vec<Arc<str>> = self.columns.iter().map(|c| c.key.clone()).collect();
        let Some(at) = keys.iter().position(|k| &**k == key) else { return self.choices().clone() };
        let floor = self.columns.iter().take_while(|c| c.locked).count().min(at);
        let to = to.clamp(floor, keys.len().saturating_sub(1));
        let moved = keys.remove(at);
        keys.insert(to, moved);
        Choices { order: if keys == self.default_order { Arc::from([]) } else { keys.into() }, ..self.choices().clone() }
    }
}

pub fn country_tag<'m>(model: &'m TableModel, row: usize, who: &Who) -> Option<&'m str> {
    let tag = model.rows.info(row).country.as_deref()?;
    who.art.as_ref().is_some_and(|art| &*art.short == tag).then_some(tag)
}

pub fn country_column(model: &TableModel) -> Option<usize> {
    let who = (1..model.columns().len()).find(|&c| model.look(c).visibility != Visibility::Hidden && model.look(c).kind == Kind::Who)?;
    (0..model.len())
        .any(|row| match model.rows.cell(row, who) {
            TableCell::Who(w) => country_tag(model, row, w).is_some(),
            _ => false,
        })
        .then_some(who)
}
