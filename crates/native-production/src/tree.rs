use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::hash::{BuildHasher, Hasher};
use std::sync::Arc;

use dataset::categories::{self, Category};
use dataset::definitions::Definitions;
use dataset::designs::{self, Design};
use dataset::keyed::{Keyed, NameKey, SharedKey};
use dataset::{Facts, Names, Shown};
use dataset::fold::Country;
use dataset::parts::{self, Row};
use dataset::rows::reason;
use widget_data::model::{Cell, Column, Paint, RowKey};
use widget_data::{Art, Bound, Fixed, Format, NumberFormat, Reason, Text, TextValue, Value};

#[derive(Clone, Default)]
struct FastHash;

struct FastHasher(u64);

impl Hasher for FastHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let mut h = self.0;
        let mut chunks = bytes.chunks_exact(8);
        for chunk in &mut chunks {
            let v = u64::from_ne_bytes(chunk.try_into().unwrap());
            h = (h.rotate_left(5) ^ v).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
        for &b in chunks.remainder() {
            h = (h.rotate_left(5) ^ u64::from(b)).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
        self.0 = h;
    }
}

impl BuildHasher for FastHash {
    type Hasher = FastHasher;

    #[inline]
    fn build_hasher(&self) -> FastHasher {
        FastHasher(0)
    }
}

pub(crate) const SCALE: u8 = 5;
const TOO_LARGE: &str = "The sum is too large to show";

pub(crate) type Id = (u32, u64, u64, u64);

const VALUE_AT: usize = 6;

pub(crate) type Path = [u64; 2];

pub(crate) fn known_text(text: &str) -> TextValue {
    Text::new(text).map_or_else(|_| TextValue::NotRecorded(reason("This text is blank in the recording")), TextValue::Known)
}

pub(crate) fn ic(raw: i128) -> Value {
    Fixed::new(raw, SCALE).map_or_else(|_| Value::NotRecorded(reason(TOO_LARGE)), Value::known)
}

pub(crate) fn not_recorded(why: &str) -> Value {
    Value::NotRecorded(reason(why))
}

pub(crate) const fn categorised(value: dataset::ColumnSpec) -> [dataset::ColumnSpec; 12] {
    let [owner, part, parent, name, paint, art, value, composition] = parts::columns(value);
    let [factory, category, category_art, category_key] = categories::COLUMNS;
    [owner, part, parent, name, paint, art, value, composition, factory, category, category_art, category_key]
}

pub(crate) const REWORKS: dataset::ColumnSpec = dataset::ColumnSpec::new(
    "reworks",
    dataset::CellKind::Value,
    "Whether this type can receive a conversion or ship refit according to the recorded equipment and design definitions",
)
.label("Refits Or Converts");

pub(crate) fn reworks_cell(definitions: &Definitions, key: &NameKey) -> Cell {
    let [NameKey::Code(LOOKED), NameKey::Spelling(spelling), targets @ ..] = key.list() else { return Cell::Empty };
    Cell::Value(crate::rework::reading(definitions, spelling, targets.first()))
}

pub(crate) fn columns(specs: &[dataset::ColumnSpec]) -> Vec<Column> {
    specs.iter().map(|c| if c.key == parts::VALUE { Column::new(c.key, c.label).format(Format::Number(NumberFormat::new(0))) } else { Column::new(c.key, c.label) }).collect()
}

fn measured(value: &Value) -> Option<(Fixed, Option<(&Reason, Bound)>)> {
    match value {
        Value::Known(v) => Some((v.get(), None)),
        Value::Zero => Some((Fixed::ZERO, None)),
        Value::Partial { value, reason, bound } => Some((*value, Some((reason, *bound)))),
        _ => None,
    }
}

pub(crate) fn part_ic(unpriced: &str, lost: &Value, ic: &Value) -> Value {
    match ic {
        Value::NotRecorded(_) | Value::NotApplicable(_) | Value::Pending(_) if lost.measured().is_some() => not_recorded(unpriced),
        ic => ic.clone(),
    }
}

pub(crate) fn small(value: &Value) -> bool {
    const BITS: u32 = 80;
    measured(value).is_none_or(|(v, _)| v.units().unsigned_abs() < 1 << BITS)
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Sum {
    total: Option<Fixed>,
    measured: u32,
    missing: Option<Reason>,
    partial: Option<Reason>,
    lower: Option<Reason>,
}

impl Sum {
    pub(crate) fn add_ic(&mut self, ic: &Value) {
        if let Value::NotRecorded(why) = ic {
            self.at_least_unless_partial(why);
        } else {
            self.add(ic);
        }
    }

    pub(crate) fn add(&mut self, value: &Value) {
        let total = self.total.unwrap_or(Fixed::ZERO);
        match value {
            Value::Known(v) => {
                self.total = total.checked_add(v.get()).ok();
                self.measured += 1;
            }
            Value::Zero => {
                self.total.get_or_insert(Fixed::ZERO);
                self.measured += 1;
            }
            Value::Partial { value, reason, bound } => {
                self.total = total.checked_add(*value).ok();
                self.measured += 1;
                match bound {
                    Bound::Partial => self.partial.get_or_insert_with(|| reason.clone()),
                    Bound::AtLeast => self.missing.get_or_insert_with(|| reason.clone()),
                };
            }
            Value::NotRecorded(why) | Value::NotApplicable(why) | Value::Pending(why) => {
                self.missing.get_or_insert_with(|| why.clone());
            }
        }
        if self.total.is_none() && self.measured > 0 {
            self.missing = Some(reason(TOO_LARGE));
        }
    }

    pub(crate) fn shift(&mut self, was: &Value, now: &Value) -> bool {
        if was == now {
            return true;
        }
        let (Some((was, was_why)), Some((now, now_why)), Some(total)) = (measured(was), measured(now), self.total) else { return false };
        if was_why != now_why {
            return false;
        }
        match total.checked_sub(was).and_then(|total| total.checked_add(now)) {
            Ok(total) => {
                self.total = Some(total);
                true
            }
            Err(_) => false,
        }
    }

    pub(crate) fn shift_part_ic(&mut self, was: &Value, now: &Value) -> bool {
        let missing = |v: &Value| matches!(v, Value::NotRecorded(_) | Value::NotApplicable(_) | Value::Pending(_));
        if missing(was) && missing(now) {
            return true;
        }
        if missing(was) || missing(now) {
            return false;
        }
        self.shift(was, now)
    }

    pub(crate) fn can_add(&self, value: &Value) -> bool {
        match value {
            Value::Known(_) | Value::Zero => true,
            Value::Partial { reason, bound: Bound::Partial, .. } => self.partial.as_ref().is_none_or(|held| held == reason),
            Value::Partial { reason, bound: Bound::AtLeast, .. } => self.missing.as_ref().is_none_or(|held| held == reason),
            Value::NotRecorded(why) | Value::NotApplicable(why) | Value::Pending(why) => self.missing.as_ref().is_none_or(|held| held == why),
        }
    }

    pub(crate) fn qualify(&mut self, why: &str) {
        self.partial.get_or_insert_with(|| reason(why));
    }

    pub(crate) fn at_least(&mut self, why: &str) {
        self.missing.get_or_insert_with(|| reason(why));
    }

    pub(crate) fn at_least_unless_partial(&mut self, why: &Reason) {
        self.lower.get_or_insert_with(|| why.clone());
    }

    pub(crate) fn at_least_if_measured(&mut self, why: &Reason) {
        if self.measured > 0 {
            self.missing.get_or_insert_with(|| why.clone());
        }
    }

    pub(crate) fn value(&self) -> Value {
        let total = self.total.unwrap_or(Fixed::ZERO);
        match (&self.missing, &self.partial, &self.lower) {
            (Some(why), ..) if self.measured == 0 || self.total.is_none() => Value::NotRecorded(why.clone()),
            (Some(why), ..) => Value::partial(total, why.clone(), Bound::AtLeast),
            (None, Some(why), _) => Value::partial(total, why.clone(), Bound::Partial),
            (None, None, Some(why)) if self.measured == 0 || self.total.is_none() => Value::NotRecorded(why.clone()),
            (None, None, Some(why)) => Value::partial(total, why.clone(), Bound::AtLeast),
            (None, None, _) => Value::known(total),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Part {
    pub code: u64,
    pub key: String,
    pub name: TextValue,
    pub paint: Option<Paint>,
    pub art: Option<Art>,
    pub named: Option<Arc<SharedKey>>,
    pub category: Option<Result<Option<Category>, String>>,
    pub reworks: Option<Cell>,
}

const FIXED: u8 = 0;
const LOOKED: u8 = 1;
const MISSING: u8 = 2;
const DESIGNED: u8 = 3;
const NO_PAINT: u8 = 4;

fn paint_key(paint: Option<Paint>) -> NameKey {
    match paint {
        Some(Paint::Series(slot)) => NameKey::Id(u64::from(slot)),
        _ => NameKey::Code(NO_PAINT),
    }
}

fn paint_cell(key: &NameKey) -> Cell {
    key.id().and_then(|slot| u8::try_from(slot).ok()).map_or(Cell::Empty, |slot| Cell::Paint(Paint::Series(slot)))
}

impl Part {
    pub(crate) fn named(code: u64, key: &str, name: &str, paint: Option<Paint>) -> Part {
        let named = SharedKey::new(NameKey::List(vec![NameKey::Code(FIXED), NameKey::Recorded(Arc::from(name)), paint_key(paint)]));
        Part { code, key: key.to_owned(), name: known_text(name), paint, art: None, named: Some(named), category: None, reworks: Some(Cell::Empty) }
    }

    pub(crate) fn looked(code: u64, key: String, names: &Names, definitions: &Definitions, spelling: &str) -> Part {
        let named = SharedKey::new(NameKey::List(vec![NameKey::Code(LOOKED), NameKey::Spelling(Arc::from(spelling))]));
        Part { code, key, name: names.text(spelling), paint: None, art: None, named: Some(named), category: Some(type_category(definitions, spelling)), reworks: None }
    }

    pub(crate) fn missing(code: u64, key: String, why: &str) -> Part {
        let named = SharedKey::new(NameKey::List(vec![NameKey::Code(MISSING), NameKey::Recorded(Arc::from(why))]));
        Part { code, key, name: TextValue::NotRecorded(reason(why)), paint: None, art: None, named: Some(named), category: None, reworks: Some(Cell::Empty) }
    }

    pub(crate) fn designed(code: u64, key: String, (design, query): (Design, NameKey)) -> Part {
        let named = SharedKey::new(NameKey::List(vec![NameKey::Code(DESIGNED), query]));
        Part { code, key, name: design.name, paint: None, art: Some(design.art), named: Some(named), category: Some(design.category), reworks: Some(Cell::Empty) }
    }

}

pub(crate) fn part_cells(facts: &Facts, key: &NameKey) -> Option<Vec<Cell>> {
    named_cells(facts, key).map(|(cells, _)| cells)
}

pub(crate) fn categorised_cells(facts: &Facts, key: &NameKey) -> Option<Vec<Cell>> {
    let (mut cells, category) = named_cells(facts, key)?;
    cells.extend(category_cells(&facts.names, category.as_ref()));
    Some(cells)
}

type Categorised = Option<Result<Option<Category>, String>>;

fn named_cells(facts: &Facts, key: &NameKey) -> Option<(Vec<Cell>, Categorised)> {
    Some(match key.list() {
        [NameKey::Code(FIXED), NameKey::Recorded(name), paint] => (vec![Cell::Text(known_text(name)), paint_cell(paint), Cell::Empty], None),
        [NameKey::Code(LOOKED), NameKey::Spelling(spelling), ..] => (vec![Cell::Text(facts.names.text(spelling)), Cell::Empty, Cell::Empty], Some(type_category(&facts.definitions, spelling))),
        [NameKey::Code(MISSING), NameKey::Recorded(why)] => (vec![Cell::Text(TextValue::NotRecorded(reason(why))), Cell::Empty, Cell::Empty], None),
        [NameKey::Code(DESIGNED), query] => {
            let design = designs::design_of_key(&facts.names, &facts.definitions, query)?;
            (vec![Cell::Text(design.name), Cell::Empty, Cell::Art(design.art)], Some(design.category))
        }
        _ => return None,
    })
}

pub(crate) fn type_category(definitions: &Definitions, spelling: &str) -> Result<Option<Category>, String> {
    definitions.equipment_category(spelling).and_then(|token| Category::of_type(token.as_deref(), false))
}

pub(crate) fn category_cells(names: &Names, category: Option<&Result<Option<Category>, String>>) -> [Cell; 4] {
    category.map_or([Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty], |category| categories::cells(names, category))
}

pub(crate) struct CategoryPalette {
    each: [[Cell; 4]; 6],
    none: [Cell; 4],
}

impl CategoryPalette {
    pub(crate) fn new(names: &Names) -> Self {
        let each = Category::ORDER.map(|category| categories::cells(names, &Ok(Some(category))));
        let none = categories::cells(names, &Ok(None));
        Self { each, none }
    }

    pub(crate) fn cells(&self, category: Option<&Result<Option<Category>, String>>) -> [Cell; 4] {
        match category {
            None => [Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty],
            Some(Ok(Some(category))) => self.each[*category as usize].clone(),
            Some(Ok(None)) => self.none.clone(),
            Some(Err(why)) => std::array::from_fn(|column| if column == 2 { Cell::Empty } else { Cell::Text(TextValue::NotRecorded(reason(why))) }),
        }
    }
}

pub(crate) fn kept_to_shown(keyed: &mut Keyed, shown: &Shown<Id>) {
    let view = shown.view();
    let mut rows: HashSet<String, FastHash> = HashSet::with_capacity_and_hasher(view.len(), FastHash);
    view.for_each_key(|key| {
        rows.insert(key.to_owned());
    });
    keyed.retain(|row| rows.contains(row));
}

pub(crate) fn drop_removed(keyed: &mut Keyed, shown: &Shown<Id>, changed: &dataset::Changed) {
    if changed.reset || !changed.removed.is_empty() {
        kept_to_shown(keyed, shown);
    }
}

struct Branch {
    part: Arc<Part>,
    sum: Sum,
    ic: Sum,
    kids: BTreeMap<u64, Branch>,
}

#[derive(Default)]
pub(crate) struct Tree {
    whole: Sum,
    whole_ic: Option<Sum>,
    unpriced: &'static str,
    bound: Option<Reason>,
    tops: BTreeMap<u64, Branch>,
    names: Option<Arc<Names>>,
    palette: Option<Arc<CategoryPalette>>,
    moves: Option<Arc<Definitions>>,
}

impl Tree {
    pub(crate) fn categorised(names: Arc<Names>) -> Tree {
        Tree { names: Some(names), ..Tree::default() }
    }

    pub(crate) fn moved_with(palette: Arc<CategoryPalette>, definitions: Arc<Definitions>) -> Tree {
        Tree { palette: Some(palette), moves: Some(definitions), ..Tree::default() }
    }

    pub(crate) fn priced_with(palette: Arc<CategoryPalette>, unpriced: &'static str) -> Tree {
        Tree { palette: Some(palette), whole_ic: Some(Sum::default()), unpriced, ..Tree::default() }
    }

    pub(crate) fn add(&mut self, path: &[Part], value: &Value) {
        self.whole.add(value);
        let mut level = &mut self.tops;
        for part in path {
            let branch = level.entry(part.code).or_insert_with(|| Branch { part: Arc::new(part.clone()), sum: Sum::default(), ic: Sum::default(), kids: BTreeMap::new() });
            branch.sum.add(value);
            level = &mut branch.kids;
        }
    }

    pub(crate) fn add_shared(&mut self, path: &[&Arc<Part>], value: &Value) {
        self.whole.add(value);
        let mut level = &mut self.tops;
        for part in path {
            let branch = level.entry(part.code).or_insert_with(|| Branch { part: Arc::clone(part), sum: Sum::default(), ic: Sum::default(), kids: BTreeMap::new() });
            branch.sum.add(value);
            level = &mut branch.kids;
        }
    }

    pub(crate) fn shift(&mut self, path: Path, was: &Value, now: &Value) -> bool {
        let mut level = &mut self.tops;
        for code in path.into_iter().filter(|&code| code != 0) {
            let Some(branch) = level.get_mut(&code).filter(|branch| branch.sum.total.is_some()) else { return false };
            if !branch.sum.shift(was, now) {
                return false;
            }
            level = &mut branch.kids;
        }
        self.whole.shift(was, now)
    }

    pub(crate) fn show_figures(&self, shown: &mut Shown<Id>, slot: u32, paths: &BTreeSet<Path>) {
        if paths.is_empty() {
            return;
        }
        shown.set_cell((slot, 0, 0, 0), VALUE_AT, Cell::Value(self.whole.value()));
        let mut last = 0;
        for &[top, mid] in paths {
            let Some(branch) = self.tops.get(&top) else { continue };
            if std::mem::replace(&mut last, top) != top {
                shown.set_cell((slot, top, 0, 0), VALUE_AT, Cell::Value(branch.sum.value()));
            }
            if let Some(leaf) = branch.kids.get(&mid) {
                shown.set_cell((slot, top, mid, 0), VALUE_AT, Cell::Value(leaf.sum.value()));
            }
        }
    }

    pub(crate) fn unpriced(&self) -> &'static str {
        self.unpriced
    }

    pub(crate) fn into_sums(self, slot: u32) -> Vec<(Id, Sum, Sum)> {
        let mut sums = vec![((slot, 0, 0, 0), self.whole, self.whole_ic.unwrap_or_default())];
        for top in self.tops.into_values() {
            sums.push(((slot, top.part.code, 0, 0), top.sum, top.ic));
            for mid in top.kids.into_values() {
                sums.push(((slot, top.part.code, mid.part.code, 0), mid.sum, mid.ic));
                for leaf in mid.kids.into_values() {
                    sums.push(((slot, top.part.code, mid.part.code, leaf.part.code), leaf.sum, leaf.ic));
                }
            }
        }
        sums
    }

    pub(crate) fn add_priced_shared(&mut self, path: &[&Arc<Part>], value: &Value, ic: &Value) {
        let part_ic = part_ic(self.unpriced, value, ic);
        self.whole.add(value);
        if let Some(whole) = &mut self.whole_ic {
            whole.add_ic(&part_ic);
        }
        let mut level = &mut self.tops;
        for (at, part) in path.iter().enumerate() {
            let branch = level.entry(part.code).or_insert_with(|| Branch { part: Arc::clone(part), sum: Sum::default(), ic: Sum::default(), kids: BTreeMap::new() });
            branch.sum.add(value);
            branch.ic.add_ic(if at + 1 == path.len() { ic } else { &part_ic });
            level = &mut branch.kids;
        }
    }

    pub(crate) fn qualify(&mut self, why: &str) {
        self.whole.qualify(why);
        if let Some(whole) = &mut self.whole_ic {
            whole.qualify(why);
        }
    }

    pub(crate) fn at_least(&mut self, why: &str) {
        fn bound(level: &mut BTreeMap<u64, Branch>, why: &Reason) {
            for branch in level.values_mut() {
                branch.sum.at_least_if_measured(why);
                branch.ic.at_least_unless_partial(why);
                bound(&mut branch.kids, why);
            }
        }
        let why = self.bound.get_or_insert_with(|| reason(why)).clone();
        self.whole.at_least(why.as_str());
        if let Some(whole) = &mut self.whole_ic {
            whole.at_least_unless_partial(&why);
        }
        bound(&mut self.tops, &why);
    }

    pub(crate) fn bound(&self) -> Option<&Reason> {
        self.bound.as_ref()
    }

    pub(crate) fn whole(&self) -> &Sum {
        &self.whole
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.tops.is_empty()
    }
}

pub(crate) struct Whole {
    pub value: Value,
    pub composition: Option<String>,
}

fn ic_of(tree: &Tree, sum: &Sum) -> Option<Value> {
    tree.whole_ic.is_some().then(|| sum.value())
}

pub(crate) fn emit(shown: &mut Shown<Id>, slot: u32, country: &Country, whole: Whole, tree: &Tree, ids: &mut Vec<Id>, mut keyed: Option<&mut Keyed>) {
    let built_palette = if tree.palette.is_none() { tree.names.as_deref().map(CategoryPalette::new) } else { None };
    let palette = tree.palette.as_deref().or(built_palette.as_ref());
    let moves = tree.moves.as_deref();
    let put = |shown: &mut Shown<Id>, ids: &mut Vec<Id>, id: Id, row: Row<'_>, named: Option<(&mut Keyed, &Arc<SharedKey>)>, category: Option<&Result<Option<Category>, String>>, reworks: Option<&Cell>, ic: Option<Value>| {
        let moved = moves.map(|definitions| match reworks {
            Some(cell) => cell.clone(),
            None => named.as_ref().map_or(Cell::Empty, |(_, key)| reworks_cell(definitions, &key.key())),
        });
        put(shown, ids, id, row, named, palette.map(|palette| palette.cells(category)), moved, ic);
    };
    let owner = country.key.as_str();
    let text = |cell: &Cell| match cell {
        Cell::Text(t) => t.clone(),
        _ => TextValue::NotRecorded(reason("The recording holds no name for this country")),
    };
    let paint = match &country.cells[1] {
        Cell::Paint(p) => Some(*p),
        _ => None,
    };
    let art = match &country.cells[2] {
        Cell::Art(a) => Some(a.clone()),
        _ => None,
    };
    let row = Row { owner, parent: None, part: None, name: text(&country.cells[0]), paint, art, value: whole.value, composition: whole.composition.as_deref().map(known_text) };
    put(shown, ids, (slot, 0, 0, 0), row, None, None, Some(&Cell::Empty), tree.whole_ic.as_ref().map(Sum::value));
    for top in tree.tops.values() {
        let row = Row { owner, parent: None, part: Some(&top.part.key), name: top.part.name.clone(), paint: top.part.paint, art: top.part.art.clone(), value: top.sum.value(), composition: None };
        put(shown, ids, (slot, top.part.code, 0, 0), row, keyed.as_deref_mut().zip(top.part.named.as_ref()), top.part.category.as_ref(), top.part.reworks.as_ref(), ic_of(tree, &top.ic));
        for mid in top.kids.values() {
            let row = Row { owner, parent: Some(&top.part.key), part: Some(&mid.part.key), name: mid.part.name.clone(), paint: mid.part.paint, art: mid.part.art.clone(), value: mid.sum.value(), composition: None };
            put(shown, ids, (slot, top.part.code, mid.part.code, 0), row, keyed.as_deref_mut().zip(mid.part.named.as_ref()), mid.part.category.as_ref(), mid.part.reworks.as_ref(), ic_of(tree, &mid.ic));
            if !mid.kids.is_empty() {
                let parent = format!("{}/{}", top.part.key, mid.part.key);
                for leaf in mid.kids.values() {
                    let row = Row { owner, parent: Some(&parent), part: Some(&leaf.part.key), name: leaf.part.name.clone(), paint: leaf.part.paint, art: leaf.part.art.clone(), value: leaf.sum.value(), composition: None };
                    put(shown, ids, (slot, top.part.code, mid.part.code, leaf.part.code), row, keyed.as_deref_mut().zip(leaf.part.named.as_ref()), leaf.part.category.as_ref(), leaf.part.reworks.as_ref(), ic_of(tree, &leaf.ic));
                }
            }
        }
    }
}

#[expect(clippy::too_many_arguments, reason = "emitting one newly inserted priced tree row takes the table, keys, palette, optional move definitions, row identity, hierarchy and figures together")]
pub(crate) fn emit_part(shown: &mut Shown<Id>, keyed: &mut Keyed, palette: &CategoryPalette, moves: Option<&Definitions>, id: Id, owner: &str, parent: Option<&str>, part: &Part, value: Value, ic: Value) {
    let row = Row { owner, parent, part: Some(&part.key), name: part.name.clone(), paint: part.paint, art: part.art.clone(), value, composition: None };
    let key: RowKey = row.key();
    if let Some(named) = part.named.as_ref() {
        keyed.set_shared(&key, named);
    }
    let mut cells = Vec::with_capacity(13 + usize::from(moves.is_some()));
    row.write_cells(&mut cells);
    cells.extend(palette.cells(part.category.as_ref()));
    if let Some(definitions) = moves {
        cells.push(part.named.as_ref().map_or(Cell::Empty, |named| reworks_cell(definitions, &named.key())));
    }
    cells.push(Cell::Value(ic));
    shown.set(id, key, cells);
}

#[expect(clippy::too_many_arguments, reason = "a part row is written with its cells, its kept name key, its category and move cells and its IC together")]
fn put(shown: &mut Shown<Id>, ids: &mut Vec<Id>, id: Id, row: Row<'_>, named: Option<(&mut Keyed, &Arc<SharedKey>)>, category: Option<[Cell; 4]>, moves: Option<Cell>, ic: Option<Value>) {
    let key: RowKey = row.key();
    if let Some((keyed, named)) = named {
        keyed.set_shared(&key, named);
    }
    let mut cells = Vec::with_capacity(8 + usize::from(category.is_some()) * 4 + usize::from(moves.is_some()) + usize::from(ic.is_some()));
    row.write_cells(&mut cells);
    if let Some(category) = category {
        cells.extend(category);
    }
    if let Some(moves) = moves {
        cells.push(moves);
    }
    if let Some(ic) = ic {
        cells.push(Cell::Value(ic));
    }
    shown.set(id, key, cells);
    ids.push(id);
}

pub(crate) fn whole_of(tree: &Tree, nothing: &str) -> Whole {
    let value = tree.whole().value();
    let composition = match &value {
        Value::Zero if tree.is_empty() => Some(nothing.to_owned()),
        Value::NotRecorded(why) if tree.is_empty() => Some(why.as_str().to_owned()),
        _ => None,
    };
    Whole { value, composition }
}
