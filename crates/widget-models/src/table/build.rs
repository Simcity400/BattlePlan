use std::collections::HashSet;
use std::fmt;
use std::marker::PhantomData;
use std::num::NonZeroU32;
use std::sync::Arc;

use scene_style::Density;
use widget_data::model::{Column, Log, RowKey, Table, TableError};
use widget_data::value::{Direction, Reason};
use widget_data::{Art, Format, Text, TextValue, Value};

use super::model::*;

pub mod kind {
    #[derive(Clone, Copy, Debug)]
    pub struct Figure;
    #[derive(Clone, Copy, Debug)]
    pub struct Text;
    #[derive(Clone, Copy, Debug)]
    pub struct Who;
    #[derive(Clone, Copy, Debug)]
    pub struct Flags;
    #[derive(Clone, Copy, Debug)]
    pub struct Icons;
    #[derive(Clone, Copy, Debug)]
    pub struct Date;
    #[derive(Clone, Copy, Debug)]
    pub struct WinRate;
    #[derive(Clone, Copy, Debug)]
    pub struct Status;
    #[derive(Clone, Copy, Debug)]
    pub struct Action;
    #[derive(Clone, Copy, Debug)]
    pub struct Pair;
    #[derive(Clone, Copy, Debug)]
    pub struct Mark;
}

#[derive(Debug)]
pub struct Col<K> {
    index: u16,
    kind: PhantomData<K>,
}

impl<K> Clone for Col<K> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<K> Copy for Col<K> {}

impl<K> Col<K> {
    pub fn index(self) -> usize {
        usize::from(self.index)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GroupId(u16);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PaneId(u16);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BuildError {
    DuplicateKey(RowKey),
    DuplicateColumn(Arc<str>),
    MissingCell { row: RowKey, column: Arc<str> },
    ForeignColumn { row: RowKey, column: usize },
    Invalid(super::valid::Invalid),
    BlankText { row: RowKey, column: Arc<str> },
    BlankReading { row: RowKey, column: Arc<str> },
    NotAFigure { column: Arc<str>, kind: Kind },
    ZeroTail,
    TooManyColumns,
    Refused(widget_data::model::Refusal),
}

impl fmt::Display for BuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BuildError::DuplicateKey(k) => write!(f, "two table rows share the key {k:?}"),
            BuildError::DuplicateColumn(c) => write!(f, "two table columns share the key {c:?}"),
            BuildError::MissingCell { row, column } => {
                write!(f, "row {row:?} has no cell for column {column:?}; give it a value or declare the column's absent reason")
            }
            BuildError::ForeignColumn { row, column } => write!(f, "row {row:?} was given a column handle {column} that this table did not make, or of another kind"),
            BuildError::Invalid(e) => write!(f, "{e}"),
            BuildError::BlankText { row, column } => write!(f, "row {row:?} gives blank text for column {column:?}; say why it is missing instead"),
            BuildError::BlankReading { row, column } => write!(f, "row {row:?} leaves the reading in column {column:?} blank; give it a value or say why it is missing"),
            BuildError::NotAFigure { column, kind } => write!(f, "column {column:?} is declared as a figure of kind {kind:?}, which holds no figure"),
            BuildError::ZeroTail => f.write_str("a log tail must hold at least one row"),
            BuildError::TooManyColumns => f.write_str("a table holds at most 65,535 columns"),
            BuildError::Refused(r) => write!(f, "{r}"),
        }
    }
}

impl std::error::Error for BuildError {}

struct Pending {
    key: RowKey,
    info: RowInfo,
    cells: Vec<Option<TableCell>>,
    name_set: bool,
}

pub struct TableBuilder {
    hour: i32,
    spec: TableSpec,
    columns: Vec<Column>,
    looks: Vec<Look>,
    absent: Vec<Option<Value>>,
    rows: Vec<Pending>,
    keys: HashSet<RowKey>,
    log: Option<Option<u32>>,
    dropped: u64,
    error: Option<BuildError>,
}

pub struct ColumnMut<'a, K> {
    b: &'a mut TableBuilder,
    col: Col<K>,
}

impl<K> ColumnMut<'_, K> {
    fn look(&mut self) -> &mut Look {
        &mut self.b.looks[self.col.index()]
    }

    pub fn id(self) -> Col<K> {
        self.col
    }

    pub fn pinned(mut self) -> Self {
        let l = self.look();
        l.pinned = true;
        l.hideable = false;
        self
    }

    pub fn priority(mut self, priority: u16) -> Self {
        self.look().priority = priority;
        self
    }

    pub fn keep(mut self) -> Self {
        self.look().hideable = false;
        self
    }

    pub fn hidden(mut self) -> Self {
        self.look().visibility = Visibility::Hidden;
        self
    }

    pub fn optional(mut self) -> Self {
        self.look().visibility = Visibility::Expanded;
        self
    }

    pub fn manual(mut self) -> Self {
        self.look().visibility = Visibility::Manual;
        self
    }

    pub fn short(mut self, label: &str) -> Self {
        self.look().short = Some(label.into());
        self
    }

    pub fn unsortable(mut self) -> Self {
        self.look().sortable = false;
        self
    }

    pub fn sort_by<J>(mut self, key: Col<J>) -> Self {
        self.look().sort_by = Some(key.index);
        self
    }

    pub fn widest(mut self, samples: &[&str]) -> Self {
        self.look().widest = samples.iter().map(|s| Arc::from(*s)).collect();
        self
    }

    pub fn unit(mut self, unit: &str) -> Self {
        self.look().unit = Some(unit.into());
        self
    }

    pub fn tone(mut self, tone: Tone) -> Self {
        self.look().tone = tone;
        self
    }

    pub fn balance(mut self) -> Self {
        self.look().balance = true;
        self
    }

    pub fn head(mut self, group: HeadGroup) -> Self {
        self.look().head = Some(group);
        self
    }

    pub fn narrow(mut self, narrow: Narrow) -> Self {
        self.look().narrow = narrow;
        self
    }

    pub fn width(mut self, width: Width) -> Self {
        self.look().width = width;
        self
    }

    pub fn fixed(mut self) -> Self {
        self.look().grow = false;
        self
    }

    pub fn grow(mut self) -> Self {
        self.look().grow = true;
        self
    }

    pub fn named(mut self) -> Self {
        self.look().names = true;
        self
    }

    pub fn icon(mut self, art: Art) -> Self {
        self.look().icon = Some(art);
        self
    }

    pub fn subject(mut self, subject: Subject) -> Self {
        self.look().subject = Some(subject);
        self
    }

    pub fn not_recorded(mut self, reason: Reason) -> Self {
        self.look().missing = Some(reason.clone());
        let i = self.col.index();
        self.b.absent[i] = Some(Value::NotRecorded(reason));
        self
    }

    pub fn partial(mut self, reason: Reason) -> Self {
        self.look().partial = Some(reason);
        self
    }

    pub fn inapplicable(mut self, word: &str) -> Self {
        self.look().inapplicable = Some(Arc::from(word));
        self
    }

    pub fn absent(self, reason: Reason) -> Self {
        let i = self.col.index();
        self.b.absent[i] = Some(Value::NotRecorded(reason));
        self
    }

    pub fn absent_as(self, value: Value) -> Self {
        let i = self.col.index();
        self.b.absent[i] = Some(value);
        self
    }
}

impl ColumnMut<'_, kind::Who> {
    pub fn trim_art(mut self) -> Self {
        self.look().trim_art = true;
        self
    }
}

impl ColumnMut<'_, kind::Flags> {
    pub fn flags_only(mut self) -> Self {
        self.look().names = false;
        self
    }

    pub fn led(mut self) -> Self {
        self.look().led = true;
        self
    }
}

impl ColumnMut<'_, kind::Figure> {
    pub fn bars(mut self) -> Self {
        self.look().bars = true;
        self
    }
}

pub struct RowMut<'a> {
    b: &'a mut TableBuilder,
    row: Option<usize>,
}

impl RowMut<'_> {
    fn pending(&mut self) -> Option<&mut Pending> {
        self.row.map(|r| &mut self.b.rows[r])
    }

    fn put(mut self, column: usize, cell: TableCell) -> Self {
        if column == super::model::INFO || self.b.looks.get(column).is_none_or(|l| !cell.matches(l)) {
            if let Some(row) = self.pending().map(|p| p.key.clone()) {
                self.b.fail(BuildError::ForeignColumn { row, column });
            }
            return self;
        }
        if let Some(p) = self.pending() {
            p.cells[column] = Some(cell);
        }
        self
    }

    fn info(mut self, f: impl FnOnce(&mut RowInfo)) -> Self {
        if let Some(p) = self.pending() {
            f(&mut p.info);
        }
        self
    }

    pub fn value(self, col: Col<kind::Figure>, value: Value) -> Self {
        self.put(col.index(), TableCell::Figure(Box::new(Figure::of(value))))
    }

    pub fn figure(self, col: Col<kind::Figure>, figure: Figure) -> Self {
        self.put(col.index(), TableCell::Figure(Box::new(figure)))
    }

    pub fn subject_text(self, col: Col<kind::Figure>, text: TextValue) -> Self {
        self.put(col.index(), TableCell::Text(text, None))
    }

    pub fn text(self, col: Col<kind::Text>, text: TextValue) -> Self {
        self.put(col.index(), TableCell::Text(text, None))
    }

    pub fn label(mut self, col: Col<kind::Text>, text: &str) -> Self {
        match Text::new(text) {
            Ok(t) => self.put(col.index(), TableCell::Text(TextValue::Known(t), None)),
            Err(_) => {
                let row = self.pending().map(|p| p.key.clone());
                if let Some(row) = row {
                    let column = self.b.columns[col.index()].key.clone();
                    self.b.fail(BuildError::BlankText { row, column });
                }
                self
            }
        }
    }


    pub fn who(self, col: Col<kind::Who>, who: Who) -> Self {
        if self.row.is_some() && who.sub.is_some() {
            self.b.spec.media.get_or_insert(Media::Standard);
        }
        self.put(col.index(), TableCell::Who(Box::new(who)))
    }

    pub fn flags(self, col: Col<kind::Flags>, flags: Vec<Who>) -> Self {
        self.put(col.index(), TableCell::Flags(FlagList::Listed(flags.into(), None)))
    }

    pub fn flags_missing(self, col: Col<kind::Flags>, reason: Reason) -> Self {
        self.put(col.index(), TableCell::Flags(FlagList::Absent(Value::NotRecorded(reason))))
    }

    pub fn icons(self, col: Col<kind::Icons>, icons: Vec<Icon>) -> Self {
        self.put(col.index(), TableCell::Icons(Icons::Listed(icons.into(), None)))
    }

    pub fn icons_missing(self, col: Col<kind::Icons>, reason: Reason) -> Self {
        self.put(col.index(), TableCell::Icons(Icons::Absent(Value::NotRecorded(reason))))
    }

    pub fn date(self, col: Col<kind::Date>, hour: Value) -> Self {
        self.put(col.index(), TableCell::Hour(hour))
    }

    pub fn at(self, col: Col<kind::Date>, hour: i32) -> Self {
        let me = self.info(|i| i.hour = Some(hour));
        me.put(col.index(), TableCell::Hour(Value::known(widget_data::Fixed::integer(i128::from(hour)))))
    }

    pub fn win_rate(self, col: Col<kind::WinRate>, won: Value, lost: Value) -> Self {
        self.put(col.index(), TableCell::WinRate(Box::new(WinRate::new(won, lost))))
    }

    pub fn status(self, col: Col<kind::Status>, status: Status) -> Self {
        self.put(col.index(), TableCell::Status(Box::new(status)))
    }

    pub fn action(self, col: Col<kind::Action>, label: &str) -> Self {
        match Text::new(label) {
            Ok(t) => self.put(col.index(), TableCell::Action(t)),
            Err(_) => self,
        }
    }

    pub fn pair(self, col: Col<kind::Pair>, a: Value, b: Value, split: Vec<Segment>) -> Self {
        self.put(col.index(), TableCell::Pair(Box::new(PairCell { a, b, split: split.into() })))
    }

    pub fn mark(self, col: Col<kind::Mark>, mark: Mark) -> Self {
        self.put(col.index(), TableCell::Mark(mark))
    }

    pub fn blank<K>(mut self, col: Col<K>) -> Self {
        if !self.b.looks[col.index()].kind.decorative()
            && let Some(row) = self.pending().map(|p| p.key.clone())
        {
            let column = self.b.columns[col.index()].key.clone();
            self.b.fail(BuildError::BlankReading { row, column });
            return self;
        }
        self.put(col.index(), TableCell::Blank)
    }

    pub fn name(mut self, name: TextValue) -> Self {
        if let Some(p) = self.pending() {
            p.info.name = name;
            p.name_set = true;
        }
        self
    }

    pub fn parent(self, parent: &str) -> Self {
        self.info(|i| i.parent = Some(RowKey::from(parent)))
    }

    pub fn open(self) -> Self {
        self.info(|i| {
            i.open = true;
            i.branch = true;
        })
    }

    pub fn branch(self) -> Self {
        self.info(|i| i.branch = true)
    }

    pub fn group(self, group: GroupId) -> Self {
        self.info(|i| i.group = Some(group.0))
    }

    pub fn pane(self, pane: PaneId) -> Self {
        self.info(|i| i.pane = Some(pane.0))
    }

    pub fn total(self) -> Self {
        self.info(|i| i.total = true)
    }

    pub fn muted(self) -> Self {
        self.info(|i| i.muted = true)
    }

    pub fn live(self) -> Self {
        self.info(|i| i.live = true)
    }

    pub fn hour(self, hour: i32) -> Self {
        self.info(|i| i.hour = Some(hour))
    }

    pub fn reveal(self, hour: i32) -> Self {
        self.info(|i| i.reveal = Some(hour))
    }

    pub fn detail(self, detail: &str, name: &str, subject: &str) -> Self {
        self.info(|i| i.detail = Some(Detail { detail: detail.into(), name: name.into(), subject: subject.into() }))
    }

    pub fn country(self, tag: &str) -> Self {
        self.info(|i| i.country = Some(tag.into()))
    }

    pub fn tip_title(self, title: &str) -> Self {
        self.info(|i| i.tip_title = Some(title.into()))
    }

    pub fn tip_note(self, note: &str) -> Self {
        self.info(|i| i.tip_note = Some(note.into()))
    }

    pub fn tips(self, lines: Vec<TipLine>) -> Self {
        self.info(|i| i.tips = lines.into())
    }

    pub fn band<'n>(self, names: impl IntoIterator<Item = &'n str>) -> Self {
        let names: Arc<[Arc<str>]> = names.into_iter().map(Arc::from).collect();
        self.info(|i| i.band = Some(names))
    }

    pub fn collect(self, into: &str, option: &str) -> Self {
        self.info(|i| i.collect = Some(Collect { into: into.into(), option: option.into() }))
    }

    pub fn shows_more(self, shown: u16) -> Self {
        self.info(|i| i.fold = Some(super::model::Fold::More(shown)))
    }

    pub fn shows_fewer(self) -> Self {
        self.info(|i| i.fold = Some(super::model::Fold::Fewer))
    }
}

fn name_from(cell: &TableCell) -> Option<TextValue> {
    match cell {
        TableCell::Who(w) => Some(w.name.clone()),
        TableCell::Text(t, _) => Some(t.clone()),
        _ => None,
    }
}

impl TableBuilder {
    pub fn new(hour: i32) -> Self {
        let info = Look { visibility: Visibility::Hidden, hideable: false, sortable: false, grow: false, ..Look::of(Kind::Mark) };
        Self {
            hour,
            spec: TableSpec::default(),
            columns: vec![Column::new("", "")],
            looks: vec![info],
            absent: vec![None],
            rows: Vec::new(),
            keys: HashSet::new(),
            log: None,
            dropped: 0,
            error: None,
        }
    }

    pub fn log(hour: i32, tail: Option<u32>) -> Self {
        let mut b = Self::new(hour);
        b.log = Some(tail);
        b.spec.order = Order::Product;
        b.spec.log = Some(LogLook { by_date: true, feed: None });
        b.spec.bars = BarsMode::Off;
        b
    }

    fn fail(&mut self, e: BuildError) {
        self.error.get_or_insert(e);
    }

    fn column<K>(&mut self, key: &str, label: &str, format: Format, kind: Kind) -> ColumnMut<'_, K> {
        if self.columns.iter().any(|c| &*c.key == key) {
            self.fail(BuildError::DuplicateColumn(key.into()));
        }
        let Ok(index) = u16::try_from(self.columns.len()) else {
            self.fail(BuildError::TooManyColumns);
            return ColumnMut { b: self, col: Col { index: 0, kind: PhantomData } };
        };
        self.columns.push(Column::new(key, label).format(format));
        let mut look = Look::of(kind);
        look.priority = index;
        self.looks.push(look);
        self.absent.push(if kind.decorative() { Some(Value::Zero) } else { None });
        for p in &mut self.rows {
            p.cells.push(None);
        }
        ColumnMut { b: self, col: Col { index, kind: PhantomData } }
    }

    pub fn figure(&mut self, key: &str, label: &str, format: Format) -> ColumnMut<'_, kind::Figure> {
        self.column(key, label, format, Kind::Figure)
    }

    pub fn figure_as(&mut self, key: &str, label: &str, format: Format, kind: Kind) -> ColumnMut<'_, kind::Figure> {
        if !matches!(kind, Kind::Figure | Kind::OutOf | Kind::Track | Kind::Share | Kind::TwoWay | Kind::Shaded | Kind::Skill) {
            self.fail(BuildError::NotAFigure { column: key.into(), kind });
        }
        self.column(key, label, format, kind)
    }

    pub fn text(&mut self, key: &str, label: &str) -> ColumnMut<'_, kind::Text> {
        self.column(key, label, Format::Integer, Kind::Text)
    }

    pub fn who(&mut self, key: &str, label: &str) -> ColumnMut<'_, kind::Who> {
        self.column(key, label, Format::Integer, Kind::Who)
    }

    pub fn flags(&mut self, key: &str, label: &str) -> ColumnMut<'_, kind::Flags> {
        self.column(key, label, Format::Integer, Kind::Flags)
    }

    pub fn icons(&mut self, key: &str, label: &str) -> ColumnMut<'_, kind::Icons> {
        self.column(key, label, Format::Integer, Kind::Icons)
    }

    pub fn date(&mut self, key: &str, label: &str) -> ColumnMut<'_, kind::Date> {
        self.column(key, label, Format::Integer, Kind::Date)
    }

    pub fn win_rate(&mut self, key: &str, label: &str) -> ColumnMut<'_, kind::WinRate> {
        self.column(key, label, Format::Integer, Kind::WinRate)
    }

    pub fn status(&mut self, key: &str, label: &str) -> ColumnMut<'_, kind::Status> {
        self.column(key, label, Format::Integer, Kind::Status)
    }

    pub fn action(&mut self, key: &str, label: &str) -> ColumnMut<'_, kind::Action> {
        self.column(key, label, Format::Integer, Kind::Action)
    }

    pub fn pair(&mut self, key: &str, label: &str, format: Format, labels: (&str, &str)) -> ColumnMut<'_, kind::Pair> {
        self.column(key, label, format, Kind::Pair).head(HeadGroup::Pair(labels.0.into(), labels.1.into()))
    }

    pub fn mark(&mut self, key: &str, label: &str) -> ColumnMut<'_, kind::Mark> {
        self.column(key, label, Format::Integer, Kind::Mark)
    }

    pub fn group(&mut self, key: &str, label: TextValue, order: i64) -> GroupId {
        self.group_with_art(key, label, order, None)
    }

    pub fn group_with_art(&mut self, key: &str, label: TextValue, order: i64, art: Option<Art>) -> GroupId {
        let at = self.spec.groups.iter().position(|g| &*g.key == key).unwrap_or_else(|| {
            let mut groups = self.spec.groups.to_vec();
            groups.push(Group { key: key.into(), label, order, art });
            self.spec.groups = groups.into();
            self.spec.groups.len() - 1
        });
        GroupId(u16::try_from(at).unwrap_or(u16::MAX))
    }

    pub fn pane(&mut self, key: &str, title: TextValue, art: Option<Art>) -> PaneId {
        let mut panes = self.spec.panes.to_vec();
        panes.push(Pane { key: key.into(), title, art });
        self.spec.panes = panes.into();
        PaneId(u16::try_from(self.spec.panes.len() - 1).unwrap_or(u16::MAX))
    }

    pub fn row(&mut self, key: &str) -> RowMut<'_> {
        let key = RowKey::from(key);
        if !self.keys.insert(key.clone()) {
            self.fail(BuildError::DuplicateKey(key));
            return RowMut { b: self, row: None };
        }
        let name = TextValue::NotApplicable(Reason::new(NO_NAME).expect("fixed reason"));
        let width = self.columns.len();
        self.rows.push(Pending { key, info: RowInfo::named(name), cells: vec![None; width], name_set: false });
        let row = Some(self.rows.len() - 1);
        RowMut { b: self, row }
    }

    pub fn sort<K>(&mut self, col: Col<K>, direction: Direction) -> &mut Self {
        self.spec.sort = Some((col.index, direction));
        self.spec.order = Order::Sorted;
        self
    }

    pub fn stored(&mut self, stored: super::model::Stored, sorted: Option<(&str, Direction)>) -> &mut Self {
        for (look, column) in self.looks.iter_mut().zip(&self.columns).skip(1) {
            look.sortable = stored.choice(&column.key).is_some();
        }
        self.spec.sort = sorted.and_then(|(key, direction)| Some((u16::try_from(self.columns.iter().position(|c| &*c.key == key)?).ok()?, direction)));
        self.spec.order = Order::Stored;
        self.spec.stored = Some(stored);
        self
    }

    pub fn product_order(&mut self) -> &mut Self {
        self.spec.order = Order::Product;
        self
    }

    pub fn product_ties(&mut self) -> &mut Self {
        self.spec.order = Order::ProductTies;
        self
    }

    pub fn ranked(&mut self) -> &mut Self {
        self.spec.ranks = Ranks::On;
        self
    }


    pub fn density(&mut self, density: Density) -> &mut Self {
        self.spec.density = density;
        self
    }

    pub fn bars(&mut self, mode: BarsMode) -> &mut Self {
        self.spec.bars = mode;
        self
    }

    pub fn scroll_when_narrow(&mut self) -> &mut Self {
        self.spec.narrow = NarrowMode::Scroll;
        self
    }

    pub fn feed(&mut self, feed: Feed) -> &mut Self {
        self.spec.log = Some(LogLook { by_date: true, feed: Some(feed) });
        self
    }

    pub fn counts(&mut self, counts: impl IntoIterator<Item = (Arc<str>, u64)>) -> &mut Self {
        self.spec.counts = counts.into_iter().collect();
        self
    }

    pub fn media_rows(&mut self) -> &mut Self {
        self.spec.media = Some(Media::Standard);
        self
    }

    pub fn landscape_rows(&mut self, title: Col<kind::Who>) -> &mut Self {
        self.spec.media = Some(Media::Landscape { column: title.index() });
        self
    }

    pub fn no_header(&mut self) -> &mut Self {
        self.spec.head = false;
        self
    }

    pub fn top(&mut self, n: u32) -> &mut Self {
        self.spec.top = Some(n);
        self
    }

    pub fn follow(&mut self, key: &str) -> &mut Self {
        self.spec.followed = Some(RowKey::from(key));
        self
    }

    pub fn emphasis(&mut self, on: bool) -> &mut Self {
        self.spec.emphasis = on;
        self
    }

    pub fn by_date(&mut self, on: bool) -> &mut Self {
        self.spec.log = Some(LogLook { by_date: on, feed: self.spec.log.and_then(|l| l.feed) });
        self
    }

    pub fn gap(&mut self, first: i32, last: i32, kind: widget_data::model::Darkness, reason: Reason) -> &mut Self {
        if !kind.is_gap() {
            return self;
        }
        let mut gaps = self.spec.gaps.to_vec();
        gaps.push(super::model::Gap { first, last, kind, reason });
        self.spec.gaps = gaps.into();
        self
    }


    pub fn paged(&mut self, newer: u64, older: u64) -> &mut Self {
        self.spec.paged = (newer > 0 || older > 0).then_some(super::model::Paged { newer, older });
        self
    }

    pub fn dropped(&mut self, dropped: u64) -> &mut Self {
        self.dropped = dropped;
        self
    }

    pub fn warn(&mut self, warning: &str) -> &mut Self {
        let mut w = self.spec.warnings.to_vec();
        if !w.iter().any(|x| &**x == warning) {
            w.push(warning.into());
        }
        self.spec.warnings = w.into();
        self
    }

    pub fn empty(&mut self, message: &str) -> &mut Self {
        self.spec.empty = Some(Empty { message: message.into(), unavailable: false, unfiltered: None });
        self
    }

    pub fn empty_matching(&mut self, matching: &str, unfiltered: &str) -> &mut Self {
        self.spec.empty = Some(Empty { message: matching.into(), unavailable: false, unfiltered: Some(unfiltered.into()) });
        self
    }

    pub fn unavailable(&mut self, message: &str) -> &mut Self {
        self.spec.empty = Some(Empty { message: message.into(), unavailable: true, unfiltered: None });
        self
    }

    pub fn refused(&mut self, reason: impl Into<widget_data::missing::Missing>) -> &mut Self {
        self.spec.refused = Some(reason.into());
        self
    }

    pub fn end_note(&mut self, note: &str) -> &mut Self {
        self.spec.end_note = Some(note.into());
        self
    }

    pub fn counted(&mut self, total: u64, one: &str, many: &str) -> &mut Self {
        self.end_note(&format!("{total} {}", if total == 1 { one } else { many }))
    }

    pub fn noun(&mut self, one: &str, many: &str) -> &mut Self {
        self.spec.noun = Some((one.into(), many.into()));
        self
    }

    pub fn foot_unit(&mut self, unit: &str) -> &mut Self {
        self.spec.foot_unit = Some(unit.into());
        self
    }

    pub fn title(&mut self, title: &str) -> &mut Self {
        self.spec.title = Some(title.into());
        self
    }

    pub fn summary(&mut self, summary: super::model::Summary) -> &mut Self {
        self.spec.summary = Some(Arc::new(summary));
        self
    }

    pub fn drill(&mut self, drill: widget_data::Drillable) -> &mut Self {
        self.spec.drill = Some(drill);
        self
    }

    pub fn picks(&mut self, option: &str) -> &mut Self {
        self.spec.picks = Some(option.into());
        self
    }

    pub fn build(self) -> Result<widget_data::model::Valid<TableModel>, BuildError> {
        if let Some(e) = self.error {
            return Err(e);
        }
        let TableBuilder { hour, mut spec, columns, looks, absent, rows, log, dropped, .. } = self;
        let branches: HashSet<RowKey> = rows.iter().filter_map(|p| p.info.parent.clone()).collect();
        let mut built: Vec<(RowKey, Vec<TableCell>)> = Vec::with_capacity(rows.len());
        for p in rows {
            let mut info = p.info;
            if branches.contains(&p.key) {
                info.branch = true;
            }
            let mut cells = Vec::with_capacity(columns.len());
            cells.push(TableCell::Blank);
            for (c, cell) in p.cells.into_iter().enumerate().skip(1) {
                let cell = match cell {
                    Some(cell) => cell,
                    None => match &absent[c] {
                        Some(_) if looks[c].kind.decorative() => TableCell::Blank,
                        Some(v) => absent_cell(looks[c].kind, v.clone()),
                        None => return Err(BuildError::MissingCell { row: p.key, column: columns[c].key.clone() }),
                    },
                };
                cells.push(declared(&looks[c], cell));
            }
            if !p.name_set
                && let Some(name) = cells.iter().find_map(name_from)
            {
                info.name = name;
            }
            cells[super::model::INFO] = TableCell::Info(Box::new(info));
            built.push((p.key, cells));
        }
        spec.looks = looks.into();
        let store = match log {
            None => {
                let mut t = Table::new(columns);
                for (k, cells) in built {
                    t.push(k.clone(), cells).map_err(|e| table_error(e, k))?;
                }
                Store::Keyed(t)
            }
            Some(tail) => {
                let mut l = match tail {
                    Some(n) => Log::bounded(columns, NonZeroU32::new(n).ok_or(BuildError::ZeroTail)?),
                    None => Log::new(columns),
                }
                .starting_at(dropped);
                for (k, cells) in built {
                    l.append(k.clone(), cells).map_err(|_| BuildError::DuplicateKey(k))?;
                }
                Store::Tail(l)
            }
        };
        super::valid::validate(&spec, &store).map_err(BuildError::Invalid)?;
        widget_data::model::Valid::new(TableModel::new(hour, spec, store)).map_err(BuildError::Refused)
    }
}

fn table_error(e: TableError, key: RowKey) -> BuildError {
    match e {
        TableError::DuplicateKey | TableError::Width => BuildError::DuplicateKey(key),
    }
}

pub fn declared(look: &Look, cell: TableCell) -> TableCell {
    if let Some(reason) = &look.missing {
        return absent_cell(look.kind, Value::NotRecorded(reason.clone()));
    }
    let Some(reason) = &look.partial else { return cell };
    let value = |v: Value| qualified(v, reason);
    let text = |t: TextValue| match t {
        TextValue::Known(text) => TextValue::Partial { text, reason: reason.clone(), bound: widget_data::Bound::Partial },
        other => other,
    };
    match cell {
        TableCell::Figure(f) => {
            let f = *f;
            TableCell::Figure(Box::new(Figure { value: value(f.value), of: f.of.map(value), ..f }))
        }
        TableCell::WinRate(w) => TableCell::WinRate(Box::new(WinRate::new(value(w.won), value(w.lost)))),
        TableCell::Pair(p) => TableCell::Pair(Box::new(PairCell { a: value(p.a), b: value(p.b), split: p.split })),
        TableCell::Hour(v) => TableCell::Hour(value(v)),
        TableCell::Text(t, note) => TableCell::Text(text(t), note),
        TableCell::Who(w) => TableCell::Who(Box::new(Who { name: text(w.name), ..*w })),
        TableCell::Status(s) => TableCell::Status(Box::new(Status { word: text(s.word), ..*s })),
        TableCell::Flags(FlagList::Listed(list, None)) => TableCell::Flags(FlagList::Listed(list, Some(reason.clone()))),
        TableCell::Icons(Icons::Listed(list, None)) => TableCell::Icons(Icons::Listed(list, Some(reason.clone()))),
        other => other,
    }
}

fn absent_cell(kind: Kind, v: Value) -> TableCell {
    let reason = v.reason().cloned().unwrap_or_else(|| Reason::new(NO_NAME).expect("fixed reason"));
    let text = || match &v {
        Value::NotApplicable(r) => TextValue::NotApplicable(r.clone()),
        Value::Pending(r) => TextValue::Pending(r.clone()),
        _ => TextValue::NotRecorded(reason.clone()),
    };
    match kind {
        Kind::Text => TableCell::Text(text(), None),
        Kind::Who => TableCell::Who(Box::new(Who::new(text()))),
        Kind::Flags => TableCell::Flags(FlagList::Absent(v)),
        Kind::Icons => TableCell::Icons(Icons::Absent(v)),
        Kind::Date => TableCell::Hour(v),
        Kind::WinRate => TableCell::WinRate(Box::new(WinRate::new(v.clone(), v))),
        Kind::Status => TableCell::Status(Box::new(Status { word: text(), mark: StatusMark::Dot, tone: Tone::Muted })),
        Kind::Pair => TableCell::Pair(Box::new(PairCell { a: v.clone(), b: v, split: Arc::from([]) })),
        Kind::Action | Kind::Mark => TableCell::Blank,
        _ => TableCell::Figure(Box::new(Figure::of(v))),
    }
}
