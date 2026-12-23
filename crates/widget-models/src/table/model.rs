use std::sync::{Arc, LazyLock};

use scene_style::Density;
use widget_data::model::{Column, DeltaError, Log, LogDelta, Model, Paint, RowKey, Spec, Table, TableDelta};
use widget_data::value::{Bound, Direction, Reason};
use widget_data::{Art, Fixed, Format, Ratio, Text, TextValue, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Figure,
    OutOf,
    Track,
    Share,
    TwoWay,
    Shaded,
    Skill,
    Text,
    Who,
    Flags,
    Icons,
    Date,
    WinRate,
    Status,
    Action,
    Pair,
    Mark,
}

impl Kind {
    pub fn numeric(self) -> bool {
        matches!(
            self,
            Kind::Figure | Kind::OutOf | Kind::Track | Kind::Share | Kind::TwoWay | Kind::Shaded | Kind::Skill | Kind::WinRate | Kind::Pair
        )
    }

    pub fn sortable(self) -> bool {
        !matches!(self, Kind::Flags | Kind::Icons | Kind::Action | Kind::Mark)
    }

    pub fn text_like(self) -> bool {
        matches!(self, Kind::Text | Kind::Who | Kind::Status)
    }

    pub fn grows(self) -> bool {
        matches!(self, Kind::Figure | Kind::OutOf | Kind::Text | Kind::Who | Kind::Icons | Kind::Flags | Kind::Pair)
    }

    pub(crate) fn decorative(self) -> bool {
        matches!(self, Kind::Action | Kind::Mark)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Tone {
    #[default]
    Plain,
    Secondary,
    Muted,
    Accent,
    Positive,
    Negative,
    Warning,
    Grey,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Narrow {
    #[default]
    Keep,
    Hide,
    Primary,
    Total,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Width {
    #[default]
    Auto,
    Slim,
    Text,
    Wide,
    Cut,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Part {
    pub label: Arc<str>,
    pub operator: Option<Arc<str>>,
    pub missing: Option<Reason>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum HeadGroup {
    ShortOver,
    Pair(Arc<str>, Arc<str>),
    Parts(Arc<[Part]>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Visibility {
    Default,
    Expanded,
    Manual,
    Hidden,
}

impl Visibility {
    pub fn optional(self) -> bool {
        matches!(self, Self::Expanded | Self::Manual)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Look {
    pub kind: Kind,
    pub priority: u16,
    pub pinned: bool,
    pub hideable: bool,
    pub sortable: bool,
    pub bars: bool,
    pub visibility: Visibility,
    pub led: bool,
    pub short: Option<Arc<str>>,
    pub widest: Arc<[Arc<str>]>,
    pub unit: Option<Arc<str>>,
    pub tone: Tone,
    pub balance: bool,
    pub head: Option<HeadGroup>,
    pub narrow: Narrow,
    pub width: Width,
    pub grow: bool,
    pub names: bool,
    pub trim_art: bool,
    pub icon: Option<Art>,
    pub missing: Option<Reason>,
    pub partial: Option<Reason>,
    pub sort_by: Option<u16>,
    pub subject: Option<Subject>,
    pub inapplicable: Option<Arc<str>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Subject {
    pub art: Option<Art>,
    pub flag: Option<Art>,
    pub sub: Option<Arc<str>>,
    pub short: Option<Arc<str>>,
    pub mark: Option<Arc<str>>,
    pub detail: Option<Detail>,
}

impl Look {
    pub fn of(kind: Kind) -> Self {
        Self {
            kind,
            priority: 0,
            pinned: false,
            hideable: true,
            sortable: kind.sortable(),
            bars: false,
            visibility: Visibility::Default,
            led: false,
            short: None,
            widest: Arc::default(),
            unit: None,
            tone: Tone::Plain,
            balance: kind == Kind::TwoWay,
            head: None,
            narrow: Narrow::Keep,
            width: Width::Auto,
            grow: kind.grows(),
            names: matches!(kind, Kind::Who | Kind::Flags),
            trim_art: false,
            icon: None,
            missing: None,
            partial: None,
            sort_by: None,
            subject: None,
            inapplicable: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Order {
    #[default]
    Sorted,
    Product,
    ProductTies,
    Stored,
}

impl Order {
    pub fn local(self) -> bool {
        matches!(self, Order::Sorted | Order::ProductTies)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Stored {
    pub option: Arc<str>,
    pub reverse: Arc<str>,
    pub reversed: bool,
    pub columns: Arc<[(Arc<str>, Arc<str>)]>,
}

impl Stored {
    pub fn choice(&self, column: &str) -> Option<&Arc<str>> {
        self.columns.iter().find(|(key, _)| &**key == column).map(|(_, choice)| choice)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Ranks {
    #[default]
    Off,
    On,
    Markers,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum BarsMode {
    Off,
    #[default]
    Sorted,
    All,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum NarrowMode {
    #[default]
    Hide,
    Scroll,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Group {
    pub key: Arc<str>,
    pub art: Option<Art>,
    pub label: TextValue,
    pub order: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Pane {
    pub key: Arc<str>,
    pub title: TextValue,
    pub art: Option<Art>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Gap {
    pub first: i32,
    pub last: i32,
    pub kind: widget_data::model::Darkness,
    pub reason: Reason,
}


#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LogLook {
    pub by_date: bool,
    pub feed: Option<Feed>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Feed {
    Day,
    Cards,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Media {
    Standard,
    Landscape { column: usize },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Empty {
    pub message: Arc<str>,
    pub unavailable: bool,
    pub unfiltered: Option<Arc<str>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SummaryPart {
    pub label: Arc<str>,
    pub paint: Paint,
    pub value: Value,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Summary {
    pub first: i32,
    pub last: i32,
    pub unit: Arc<str>,
    pub total: Value,
    pub parts: Vec<SummaryPart>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TableSpec {
    pub looks: Arc<[Look]>,
    pub sort: Option<(u16, Direction)>,
    pub order: Order,
    pub ranks: Ranks,
    pub density: Density,
    pub bars: BarsMode,
    pub narrow: NarrowMode,
    pub media: Option<Media>,
    pub head: bool,
    pub top: Option<u32>,
    pub groups: Arc<[Group]>,
    pub panes: Arc<[Pane]>,
    pub log: Option<LogLook>,
    pub gaps: Arc<[Gap]>,
    pub followed: Option<RowKey>,
    pub emphasis: bool,
    pub warnings: Arc<[Arc<str>]>,
    pub empty: Option<Empty>,
    pub refused: Option<widget_data::missing::Missing>,
    pub end_note: Option<Arc<str>>,
    pub title: Option<Arc<str>>,
    pub summary: Option<Arc<Summary>>,
    pub paged: Option<Paged>,
    pub noun: Option<(Arc<str>, Arc<str>)>,
    pub foot_unit: Option<Arc<str>>,
    pub drill: Option<widget_data::Drillable>,
    pub total: Option<widget_data::frame::Total>,
    pub counts: Arc<[(Arc<str>, u64)]>,
    pub picks: Option<Arc<str>>,
    pub stored: Option<Stored>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Paged {
    pub newer: u64,
    pub older: u64,
}

impl Default for TableSpec {
    fn default() -> Self {
        Self {
            looks: Arc::default(),
            sort: None,
            order: Order::Sorted,
            ranks: Ranks::Off,
            density: scene_style::CONTROL_DENSITY,
            bars: BarsMode::Sorted,
            narrow: NarrowMode::Hide,
            media: None,
            head: true,
            top: None,
            groups: Arc::default(),
            panes: Arc::default(),
            log: None,
            gaps: Arc::default(),
            followed: None,
            emphasis: true,
            warnings: Arc::default(),
            empty: None,
            refused: None,
            end_note: None,
            title: None,
            summary: None,
            paged: None,
            noun: None,
            foot_unit: None,
            drill: None,
            total: None,
            counts: Arc::default(),
            picks: None,
            stored: None,
        }
    }
}

pub use widget_data::tooltip::Tone as TipTone;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TipFigure {
    Value(Value, Format),
    Text(TextValue),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TipLine {
    pub label: Arc<str>,
    pub art: Option<Art>,
    pub figure: TipFigure,
    pub tone: TipTone,
    pub indent: bool,
    pub divider: bool,
    pub strong: bool,
    pub restates: Option<Restates>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Restates {
    Column(Arc<str>),
    Note(Arc<str>),
    Sub,
}

impl TipLine {
    pub fn of_column(self, column: impl Into<Arc<str>>) -> Self {
        Self { restates: Some(Restates::Column(column.into())), ..self }
    }

    pub fn of_note(self, column: impl Into<Arc<str>>) -> Self {
        Self { restates: Some(Restates::Note(column.into())), ..self }
    }

    pub fn of_sub(self) -> Self {
        Self { restates: Some(Restates::Sub), ..self }
    }

    pub fn value(label: impl Into<Arc<str>>, value: Value, format: Format) -> Self {
        Self { label: label.into(), art: None, figure: TipFigure::Value(value, format), tone: TipTone::Default, indent: false, divider: false, strong: false, restates: None }
    }

    pub fn text(label: impl Into<Arc<str>>, text: TextValue) -> Self {
        Self { label: label.into(), art: None, figure: TipFigure::Text(text), tone: TipTone::Default, indent: false, divider: false, strong: false, restates: None }
    }

    pub fn tone(self, tone: TipTone) -> Self {
        Self { tone, ..self }
    }

    pub fn indent(self) -> Self {
        Self { indent: true, ..self }
    }

    pub fn divider(self) -> Self {
        Self { divider: true, ..self }
    }

    pub fn strong(self) -> Self {
        Self { strong: true, ..self }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Detail {
    pub detail: Arc<str>,
    pub name: Arc<str>,
    pub subject: Arc<str>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RowInfo {
    pub name: TextValue,
    pub parent: Option<RowKey>,
    pub branch: bool,
    pub open: bool,
    pub group: Option<u16>,
    pub pane: Option<u16>,
    pub total: bool,
    pub muted: bool,
    pub live: bool,
    pub hour: Option<i32>,
    pub reveal: Option<i32>,
    pub detail: Option<Detail>,
    pub country: Option<Arc<str>>,
    pub tip_title: Option<Arc<str>>,
    pub tip_note: Option<Arc<str>>,
    pub tips: Arc<[TipLine]>,
    pub band: Option<Arc<[Arc<str>]>>,
    pub collect: Option<Collect>,
    pub fold: Option<Fold>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Fold {
    More(u16),
    Fewer,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Collect {
    pub into: Arc<str>,
    pub option: Arc<str>,
}

impl RowInfo {
    pub fn sits_like(&self, other: &Self) -> bool {
        self.name == other.name
            && self.parent == other.parent
            && (self.branch, self.open, self.group, self.pane, self.total) == (other.branch, other.open, other.group, other.pane, other.total)
            && (self.live, self.hour, self.reveal, self.fold) == (other.live, other.hour, other.reveal, other.fold)
    }

    pub fn draws_like(&self, other: &Self) -> bool {
        self.sits_like(other) && self.muted == other.muted && self.detail == other.detail && self.country == other.country && self.band == other.band && self.collect == other.collect
    }

    pub fn named(name: TextValue) -> Self {
        Self {
            name,
            parent: None,
            branch: false,
            open: false,
            group: None,
            pane: None,
            total: false,
            muted: false,
            live: false,
            hour: None,
            reveal: None,
            detail: None,
            country: None,
            tip_title: None,
            tip_note: None,
            tips: Arc::default(),
            band: None,
            collect: None,
            fold: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Who {
    pub name: TextValue,
    pub paint: Option<Paint>,
    pub art: Option<Art>,
    pub note: Option<Text>,
    pub sub: Option<TextValue>,
}

pub const NO_NAME: &str = "This recording does not hold this name";

impl Who {
    pub fn new(name: TextValue) -> Self {
        Self { name, paint: None, art: None, note: None, sub: None }
    }

    pub fn named(name: &str) -> Self {
        Self::new(TextValue::from_option(Some(name), Reason::new(NO_NAME).expect("fixed reason")))
    }

    pub fn paint(self, paint: Paint) -> Self {
        Self { paint: Some(paint), ..self }
    }

    pub fn art(self, art: Art) -> Self {
        Self { art: Some(art), ..self }
    }

    pub fn note(self, note: &str) -> Self {
        Self { note: Text::new(note).ok(), ..self }
    }

    pub fn sub(self, sub: TextValue) -> Self {
        Self { sub: Some(sub), ..self }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Segment {
    pub share: Fixed,
    pub paint: Paint,
    pub hatched: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Figure {
    pub value: Value,
    pub of: Option<Value>,
    pub bar: Option<Value>,
    pub sort: Option<Value>,
    pub paint: Option<Paint>,
    pub note: Option<Text>,
    pub prefix: Option<Text>,
    pub art: Option<Art>,
    pub split: Arc<[Segment]>,
    pub tips: Arc<[TipLine]>,
    pub tip_label: Option<Arc<str>>,
    pub alert: bool,
    pub strong: bool,
    pub note_tone: Tone,
    pub mark: Option<Tone>,
    pub band: Option<Band>,
    pub format: Option<Format>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct Extras {
    pub of: Option<Value>,
    pub bar: Option<Value>,
    pub sort: Option<Value>,
    pub paint: Option<Paint>,
    pub note: Option<Text>,
    pub prefix: Option<Text>,
    pub art: Option<Art>,
    pub split: Arc<[Segment]>,
    pub tips: Arc<[TipLine]>,
    pub tip_label: Option<Arc<str>>,
    pub alert: bool,
    pub strong: bool,
    pub note_tone: Tone,
    pub mark: Option<Tone>,
    pub band: Option<Band>,
    pub format: Option<Format>,
}

static NO_EXTRAS: LazyLock<Extras> = LazyLock::new(Extras::default);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FigureCell {
    pub value: Value,
    extras: Option<Box<Extras>>,
}

impl FigureCell {
    pub fn of(value: Value) -> Self {
        Self { value, extras: None }
    }

    pub(super) fn qualified(self, by: impl Fn(Value) -> Value) -> Self {
        let extras = self.extras.map(|extras| Box::new(Extras { of: extras.of.map(&by), ..*extras }));
        Self { value: by(self.value), extras }
    }
}

impl std::ops::Deref for FigureCell {
    type Target = Extras;

    fn deref(&self) -> &Extras {
        self.extras.as_deref().unwrap_or(&NO_EXTRAS)
    }
}

impl From<Figure> for FigureCell {
    fn from(figure: Figure) -> Self {
        let Figure { value, of, bar, sort, paint, note, prefix, art, split, tips, tip_label, alert, strong, note_tone, mark, band, format } = figure;
        let extras = Extras { of, bar, sort, paint, note, prefix, art, split, tips, tip_label, alert, strong, note_tone, mark, band, format };
        Self { value, extras: (extras != *NO_EXTRAS).then(|| Box::new(extras)) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BandPart {
    Single,
    First,
    Middle,
    Last,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Band {
    pub part: BandPart,
    pub label: bool,
}

impl Band {
    pub fn run(rows: usize) -> Vec<Band> {
        let label = usize::midpoint(0, rows.saturating_sub(1));
        (0..rows)
            .map(|at| {
                let part = match (rows, at) {
                    (1, _) => BandPart::Single,
                    (_, 0) => BandPart::First,
                    (n, at) if at + 1 == n => BandPart::Last,
                    _ => BandPart::Middle,
                };
                Band { part, label: at == label }
            })
            .collect()
    }
}

impl Figure {
    pub fn of(value: Value) -> Self {
        Self {
            value,
            of: None,
            bar: None,
            sort: None,
            paint: None,
            note: None,
            prefix: None,
            art: None,
            split: Arc::default(),
            tips: Arc::default(),
            tip_label: None,
            alert: false,
            strong: false,
            note_tone: Tone::Plain,
            mark: None,
            band: None,
            format: None,
        }
    }

    pub fn formatted(self, format: Format) -> Self {
        Self { format: Some(format), ..self }
    }

    pub fn toned_note(self, note: &str, tone: Tone) -> Self {
        Self { note: Text::new(note).ok(), note_tone: tone, ..self }
    }

    pub fn marked(self, tone: Tone) -> Self {
        Self { mark: Some(tone), ..self }
    }

    pub fn banded(self, band: Band) -> Self {
        Self { band: Some(band), ..self }
    }

    pub fn paint(self, paint: Paint) -> Self {
        Self { paint: Some(paint), ..self }
    }

    pub fn bar(self, fraction: Value) -> Self {
        Self { bar: Some(fraction), ..self }
    }

    pub fn sort(self, sort: Value) -> Self {
        Self { sort: Some(sort), ..self }
    }

    pub fn out_of(self, of: Value) -> Self {
        Self { of: Some(of), ..self }
    }

    pub fn note(self, note: &str) -> Self {
        Self { note: Text::new(note).ok(), ..self }
    }

    pub fn prefix(self, prefix: &str) -> Self {
        Self { prefix: Text::new(prefix).ok(), ..self }
    }

    pub fn art(self, art: Art) -> Self {
        Self { art: Some(art), ..self }
    }

    pub fn split(self, split: Vec<Segment>) -> Self {
        Self { split: split.into(), ..self }
    }

    pub fn tips(self, tips: Vec<TipLine>) -> Self {
        Self { tips: tips.into(), ..self }
    }

    pub fn alert(self) -> Self {
        Self { alert: true, ..self }
    }

    pub fn strong(self) -> Self {
        Self { strong: true, ..self }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum FlagList {
    Listed(Arc<[Who]>, Option<Reason>),
    Absent(Value),
}

pub(crate) const NO_DECIDED: &str = "No battles with known results.";
pub(crate) const RATE_TOO_LARGE: &str = "The battle counts are too large to give a rate.";

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct WinRate {
    pub won: Value,
    pub lost: Value,
    pub rate: Value<Ratio>,
}

impl WinRate {
    pub fn new(won: Value, lost: Value) -> Self {
        let rate = rate_of(&won, &lost);
        Self { won, lost, rate }
    }
}

fn fixed_reason(text: &str) -> Reason {
    Reason::new(text).expect("fixed reason")
}

fn rate_of(won: &Value, lost: &Value) -> Value<Ratio> {
    match (won.reading(), lost.reading()) {
        (Err(a), Err(b)) => return a.worse(b).into(),
        (Err(a), _) | (_, Err(a)) => return a.into(),
        _ => {}
    }
    for v in [won, lost] {
        if let Value::Partial { reason, .. } = v {
            return Value::NotRecorded(reason.clone());
        }
    }
    let Ok(decided) = Value::sum([won, lost]) else { return Value::NotApplicable(fixed_reason(RATE_TOO_LARGE)) };
    if decided.exact().is_some_and(Fixed::is_zero) {
        return Value::NotApplicable(fixed_reason(NO_DECIDED));
    }
    won.share(&decided).unwrap_or_else(|_| Value::NotApplicable(fixed_reason(RATE_TOO_LARGE)))
}

pub fn qualified(value: Value, reason: &Reason) -> Value {
    match value.exact() {
        Some(v) => Value::partial(v, reason.clone(), Bound::Partial),
        None => value,
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Icon {
    pub art: Art,
    pub name: Text,
    pub count: Option<u32>,
    pub detail: Option<TextValue>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Icons {
    Listed(Arc<[Icon]>, Option<Reason>),
    Absent(Value),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StatusMark {
    Dot,
    Outline,
    Fill,
    Half,
    Cross,
    Dash,
    Won,
    Lost,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Status {
    pub word: TextValue,
    pub mark: StatusMark,
    pub tone: Tone,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Glyph {
    Helmet,
    Place,
    Loss,
    Transfer,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Mark {
    Art(Art),
    Tile(Art),
    Glyph(Glyph),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PairCell {
    pub a: Value,
    pub b: Value,
    pub split: Arc<[Segment]>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub enum TableCell {
    Info(Box<RowInfo>),
    #[default]
    Blank,
    Figure(FigureCell),
    Text(TextValue, Option<Text>),
    Who(Box<Who>),
    Flags(FlagList),
    Icons(Icons),
    Hour(Value),
    WinRate(Box<WinRate>),
    Status(Box<Status>),
    Action(Text),
    Pair(Box<PairCell>),
    Mark(Mark),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SortKey<'a> {
    Value(&'a Value),
    Rate(&'a Value<Ratio>),
    Text(&'a TextValue),
    None,
}

impl TableCell {
    pub fn figure(&self) -> Option<&FigureCell> {
        match self {
            TableCell::Figure(f) => Some(f),
            _ => None,
        }
    }

    pub fn info(&self) -> Option<&RowInfo> {
        match self {
            TableCell::Info(i) => Some(i),
            _ => None,
        }
    }

    pub fn applies(&self) -> bool {
        let applies = |v: &Value| !matches!(v, Value::NotApplicable(_));
        let says = |t: &TextValue| !matches!(t, TextValue::NotApplicable(_));
        match self {
            TableCell::Info(_) | TableCell::Blank => false,
            TableCell::Figure(f) => applies(&f.value),
            TableCell::Text(t, _) => says(t),
            TableCell::Who(w) => says(&w.name),
            TableCell::Status(s) => says(&s.word),
            TableCell::Hour(v) | TableCell::Flags(FlagList::Absent(v)) | TableCell::Icons(Icons::Absent(v)) => applies(v),
            TableCell::Pair(p) => applies(&p.a) || applies(&p.b),
            TableCell::WinRate(w) => applies(&w.won) || applies(&w.lost),
            TableCell::Flags(FlagList::Listed(..)) | TableCell::Icons(Icons::Listed(..)) | TableCell::Action(_) | TableCell::Mark(_) => true,
        }
    }

    pub fn unrecorded(&self) -> Option<&Reason> {
        fn unread(v: &Value) -> Option<&Reason> {
            match v {
                Value::NotRecorded(reason) => Some(reason),
                _ => None,
            }
        }
        match self {
            TableCell::Figure(f) if f.of.as_ref().is_none_or(|of| unread(of).is_some()) && f.tips.is_empty() && f.note.is_none() && f.prefix.is_none() => unread(&f.value),
            TableCell::Figure(_) => None,
            TableCell::Text(TextValue::NotRecorded(reason), _) => Some(reason),
            TableCell::Status(s) => match &s.word {
                TextValue::NotRecorded(reason) => Some(reason),
                _ => None,
            },
            TableCell::Hour(v) | TableCell::Flags(FlagList::Absent(v)) | TableCell::Icons(Icons::Absent(v)) => unread(v),
            TableCell::Pair(p) => unread(&p.a).filter(|_| unread(&p.b).is_some()),
            TableCell::WinRate(w) => unread(&w.won).filter(|_| unread(&w.lost).is_some()),
            _ => None,
        }
    }

    pub fn shown_values(&self) -> impl Iterator<Item = &Value> {
        let (a, b) = match self {
            TableCell::Figure(f) => (Some(&f.value), f.of.as_ref()),
            TableCell::Pair(p) => (Some(&p.a), Some(&p.b)),
            TableCell::WinRate(w) => (Some(&w.won), Some(&w.lost)),
            _ => (None, None),
        };
        a.into_iter().chain(b)
    }

    pub fn value(&self) -> Option<&Value> {
        match self {
            TableCell::Figure(f) => Some(&f.value),
            TableCell::Hour(v) => Some(v),
            TableCell::Pair(p) => Some(&p.a),
            _ => None,
        }
    }

    pub fn matches(&self, look: &Look) -> bool {
        if look.kind == Kind::Figure && look.subject.is_some() && matches!(self, TableCell::Text(_, None)) {
            return true;
        }
        matches!(
            (self, look.kind),
            (TableCell::Blank, _)
                | (TableCell::Figure(_), Kind::Figure | Kind::OutOf | Kind::Track | Kind::Share | Kind::TwoWay | Kind::Shaded | Kind::Skill)
                | (TableCell::Text(..), Kind::Text)
                | (TableCell::Who(_), Kind::Who)
                | (TableCell::Flags(_), Kind::Flags)
                | (TableCell::Icons(_), Kind::Icons)
                | (TableCell::Hour(_), Kind::Date)
                | (TableCell::WinRate(_), Kind::WinRate)
                | (TableCell::Status(_), Kind::Status)
                | (TableCell::Action(_), Kind::Action)
                | (TableCell::Pair(_), Kind::Pair)
                | (TableCell::Mark(_), Kind::Mark)
        )
    }
}

pub const INFO: usize = 0;

#[derive(Clone, Debug, PartialEq)]
pub enum Store {
    Keyed(Table<TableCell>),
    Tail(Log<TableCell>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum StoreDelta {
    Keyed(TableDelta<TableCell>),
    Tail(LogDelta<TableCell>),
    Reset(Store),
}

impl Store {
    pub fn len(&self) -> usize {
        match self {
            Store::Keyed(t) => t.len(),
            Store::Tail(l) => l.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn columns(&self) -> &[Column] {
        match self {
            Store::Keyed(t) => t.columns(),
            Store::Tail(l) => l.columns(),
        }
    }

    pub fn key(&self, row: usize) -> &RowKey {
        match self {
            Store::Keyed(t) => &t.rows()[row].key,
            Store::Tail(l) => &l.row_at(row).expect("row in log").key,
        }
    }

    pub fn position(&self, key: &RowKey) -> Option<usize> {
        match self {
            Store::Keyed(t) => t.position(key),
            Store::Tail(l) => l.position(key),
        }
    }

    pub fn cell(&self, row: usize, column: usize) -> &TableCell {
        static BLANK: TableCell = TableCell::Blank;
        match self {
            Store::Keyed(t) => t.get(row, column),
            Store::Tail(l) => l.get(row, column),
        }
        .unwrap_or(&BLANK)
    }

    pub fn info(&self, row: usize) -> &RowInfo {
        self.cell(row, INFO).info().expect("every row carries its info first")
    }

    pub fn cells(&self, row: usize) -> &[TableCell] {
        match self {
            Store::Keyed(t) => t.rows().get(row).map_or(&[], |r| &r.cells[..]),
            Store::Tail(l) => l.row_at(row).map_or(&[], |r| &r.cells[..]),
        }
    }
}

impl Model for Store {
    type Delta = StoreDelta;

    fn diff(&self, next: &Self) -> StoreDelta {
        match (self, next) {
            (Store::Keyed(a), Store::Keyed(b)) => StoreDelta::Keyed(a.diff(b)),
            (Store::Tail(a), Store::Tail(b)) => StoreDelta::Tail(a.diff(b)),
            _ => StoreDelta::Reset(next.clone()),
        }
    }

    fn check(&self) -> Result<(), widget_data::model::Refusal> {
        Ok(())
    }

    fn admits(&self, _: &StoreDelta) -> Result<(), widget_data::model::Refusal> {
        Ok(())
    }

    fn change(&mut self, d: &StoreDelta) -> Result<(), DeltaError> {
        match (self, d) {
            (Store::Keyed(a), StoreDelta::Keyed(d)) => a.change(d),
            (Store::Tail(a), StoreDelta::Tail(d)) => a.change(d),
            (me, StoreDelta::Reset(s)) => {
                *me = s.clone();
                Ok(())
            }
            _ => Err(DeltaError::Kind),
        }
    }
}

impl StoreDelta {
    pub fn is_empty(&self) -> bool {
        match self {
            StoreDelta::Keyed(d) => d.is_empty(),
            StoreDelta::Tail(d) => d.is_empty(),
            StoreDelta::Reset(_) => false,
        }
    }

    pub fn reorders(&self) -> bool {
        match self {
            StoreDelta::Keyed(d) => d.reorders(),
            StoreDelta::Tail(d) => d.reorders(),
            StoreDelta::Reset(_) => true,
        }
    }

    pub fn rebuilds(&self) -> bool {
        match self {
            StoreDelta::Keyed(d) => d.reorders(),
            StoreDelta::Tail(d) => d.reset.is_some(),
            StoreDelta::Reset(_) => true,
        }
    }

    pub fn changed(&self) -> Vec<(&RowKey, u32)> {
        match self {
            StoreDelta::Keyed(d) => d.cells.iter().map(|(k, c, _)| (k, *c)).collect(),
            StoreDelta::Tail(d) => d.cells.iter().map(|(k, c, _)| (k, *c)).collect(),
            StoreDelta::Reset(_) => Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TableModel {
    pub hour: i32,
    pub spec: Spec<TableSpec>,
    pub rows: Store,
}

impl TableModel {
    pub fn new(hour: i32, spec: TableSpec, rows: Store) -> Self {
        Self { hour, spec: Spec(spec), rows }
    }

    pub fn drilled(mut self, drill: widget_data::Drillable, total: widget_data::frame::Total) -> Self {
        self.spec.0.drill = Some(drill);
        self.spec.0.total = Some(total);
        self
    }

    pub fn row_drill(&self, row: usize) -> Option<&widget_data::drill::Into> {
        let drill = self.spec().drill.as_ref()?;
        let key = self.rows.key(row).as_str();
        drill.part(key).filter(|_| self.column(key).is_none())
    }

    pub fn totalled(mut self, total: widget_data::frame::Total) -> Self {
        self.spec.0.total = Some(total);
        self
    }

    pub fn hour(&self) -> i32 {
        self.hour
    }

    pub fn rows(&self) -> &Store {
        &self.rows
    }

    pub fn spec(&self) -> &TableSpec {
        &self.spec.0
    }

    pub fn columns(&self) -> &[Column] {
        self.rows.columns()
    }

    pub fn illustrated(&self, column: usize) -> bool {
        self.spec().media == Some(Media::Landscape { column })
    }

    pub fn look(&self, column: usize) -> &Look {
        &self.spec.0.looks[column]
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn column(&self, key: &str) -> Option<usize> {
        self.columns().iter().position(|c| &*c.key == key)
    }

    pub fn heading(&self, row: usize) -> bool {
        self.rows.info(row).branch && (INFO + 1..self.columns().len()).all(|c| matches!(self.look(c).kind, Kind::Who) || self.look(c).kind.decorative() || !self.rows.cell(row, c).applies())
    }

    fn readings(&self, column: usize) -> impl Iterator<Item = &TableCell> {
        (0..self.rows.len()).filter(|&row| !self.rows.info(row).total && !self.heading(row)).map(move |row| self.rows.cell(row, column))
    }

    pub fn idle(&self, column: usize) -> bool {
        let look = self.look(column);
        if look.kind == Kind::Mark && look.inapplicable.is_some() {
            return false;
        }
        let mut readings = self.readings(column).peekable();
        readings.peek().is_some() && readings.all(|cell| !cell.applies())
    }

    pub fn constant(&self, column: usize) -> Option<usize> {
        let look = self.look(column);
        if look.visibility == Visibility::Manual {
            return None;
        }
        let worded = matches!(look.kind, Kind::Text | Kind::Who | Kind::Date | Kind::Status | Kind::Pair | Kind::Flags);
        let counted = matches!(look.kind, Kind::Figure | Kind::OutOf | Kind::Track | Kind::Share);
        if column == INFO + 1 || look.pinned || (look.kind == Kind::Flags && look.led && !look.hideable) || !(worded || counted) {
            return None;
        }
        let zero = |cell: &TableCell| cell.value().is_some_and(Value::is_zero);
        let mut rows = (0..self.rows.len()).filter(|&row| !self.rows.info(row).total && !self.heading(row));
        let first = rows.next()?;
        let cell = self.rows.cell(first, column);
        if !cell.applies() || cell.unrecorded().is_some() || (counted && !zero(cell)) {
            return None;
        }
        let mut others = 0;
        for row in rows {
            let other = self.rows.cell(row, column);
            if if worded { other != cell } else { !zero(other) } {
                return None;
            }
            others += 1;
        }
        (others > 0).then_some(first)
    }

    pub fn unheld(&self, column: usize) -> Option<Vec<Reason>> {
        if let Some(reason) = &self.look(column).missing {
            return Some(vec![reason.clone()]);
        }
        let mut reasons: Vec<Reason> = Vec::new();
        for cell in self.readings(column) {
            let reason = cell.unrecorded()?;
            if !reasons.contains(reason) {
                reasons.push(reason.clone());
            }
        }
        (!reasons.is_empty()).then_some(reasons)
    }

    pub fn body(&self) -> Option<widget_data::Body> {
        use widget_data::body::{EmptyReason, Refusal};
        let spec = self.spec();
        if let Some(reason) = &spec.refused {
            let refusal = Refusal { subject: spec.title.as_ref().map(ToString::to_string), cause: None, reason: reason.clone(), detail: reason.to_string() };
            return Some(widget_data::Body::Refused { refusal });
        }
        let rows = !self.is_empty() && super::order::shown_rows(&self.rows, self.hour).is_none_or(|v| v.contains(&true));
        if rows || spec.gaps.iter().any(|g| g.first <= self.hour) {
            return None;
        }
        let empty = spec.empty.as_ref();
        if empty.is_some_and(|e| e.unavailable) {
            return Some(widget_data::Body::NotApplicable { reason: empty.map_or_else(String::new, |e| e.message.to_string()) });
        }
        Some(widget_data::Body::Empty { reason: EmptyReason::Nothing { message: empty.map(|e| e.message.to_string()) } })
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct TableModelDelta {
    pub hour: Option<i32>,
    pub spec: Option<TableSpec>,
    pub rows: Option<StoreDelta>,
}

impl TableModelDelta {
    pub fn is_empty(&self) -> bool {
        self.hour.is_none() && self.spec.is_none() && self.rows.as_ref().is_none_or(StoreDelta::is_empty)
    }
}

impl Model for TableModel {
    type Delta = TableModelDelta;

    fn names_countries(&self) -> bool {
        let flagged = |cell: &TableCell| match cell {
            TableCell::Who(who) => who.art.as_ref().is_some_and(Art::is_flag),
            TableCell::Flags(FlagList::Listed(items, _)) => !items.is_empty(),
            _ => false,
        };
        self.rows.len() == 0 || (0..self.rows.len()).any(|row| (0..self.columns().len()).any(|column| flagged(self.rows.cell(row, column))))
    }

    fn diff(&self, next: &Self) -> TableModelDelta {
        let rows = self.rows.diff(&next.rows);
        TableModelDelta { hour: (self.hour != next.hour).then_some(next.hour), spec: self.spec.diff(&next.spec), rows: (!rows.is_empty()).then_some(rows) }
    }

    fn check(&self) -> Result<(), widget_data::model::Refusal> {
        super::valid::validate(&self.spec.0, &self.rows).map_err(widget_data::model::Refusal::from)
    }

    fn admits(&self, d: &TableModelDelta) -> Result<(), widget_data::model::Refusal> {
        self.refusal(d).map_or(Ok(()), |e| Err(e.into()))
    }

    fn change(&mut self, d: &TableModelDelta) -> Result<(), DeltaError> {
        if let Some(r) = &d.rows {
            if d.spec.is_some() || r.rebuilds() {
                let mut rows = self.rows.clone();
                rows.change(r)?;
                self.rows = rows;
            } else {
                self.rows.change(r)?;
            }
        }
        self.commit(d)
    }
}

enum Refused {
    Delta,
    Invalid(super::valid::Invalid),
}

impl TableModel {
    pub fn refusal(&self, d: &TableModelDelta) -> Option<super::valid::Invalid> {
        match self.prepare(d) {
            Err(Refused::Invalid(e)) => Some(e),
            _ => None,
        }
    }

    fn prepare(&self, d: &TableModelDelta) -> Result<Option<Store>, Refused> {
        if d.spec.is_none() && !d.rows.as_ref().is_some_and(StoreDelta::rebuilds) {
            if let Some(r) = &d.rows {
                self.check_rows(r).map_err(Refused::Invalid)?;
            }
            return Ok(None);
        }
        let spec = d.spec.as_ref().unwrap_or(&self.spec.0);
        let Some(r) = &d.rows else {
            super::valid::validate(spec, &self.rows).map_err(Refused::Invalid)?;
            return Ok(None);
        };
        let mut rows = self.rows.clone();
        rows.change(r).map_err(|_| Refused::Delta)?;
        super::valid::validate(spec, &rows).map_err(Refused::Invalid)?;
        Ok(Some(rows))
    }

    fn check_rows(&self, r: &StoreDelta) -> Result<(), super::valid::Invalid> {
        use widget_data::hash::HashMap;
        let (spec, columns) = (&self.spec.0, self.rows.columns());
        let none: &[widget_data::model::Row<TableCell>] = &[];
        let (cells, appended, dropped) = match r {
            StoreDelta::Keyed(d) => (&d.cells[..], none, 0),
            StoreDelta::Tail(d) => (&d.cells[..], &d.appended[..], usize::try_from(d.dropped).unwrap_or(usize::MAX)),
            StoreDelta::Reset(_) => return Ok(()),
        };
        for (key, column, cell) in cells {
            super::valid::cell_at(spec, columns, key, *column as usize, cell)?;
        }
        for row in appended {
            super::valid::row(spec, columns, &row.key, &row.cells)?;
        }
        if !cells.iter().any(|(_, c, _)| *c as usize == INFO) && dropped == 0 && appended.is_empty() {
            return Ok(());
        }
        let dropped = dropped.min(self.rows.len());
        let resident = self.rows.len() - dropped;
        let infos: HashMap<&RowKey, &RowInfo> = cells.iter().filter(|(_, c, _)| *c as usize == INFO).filter_map(|(k, _, cell)| cell.info().map(|i| (k, i))).collect();
        let key = |i: usize| if i < resident { self.rows.key(dropped + i) } else { &appended[i - resident].key };
        let info = |i: usize| {
            let k = key(i);
            infos.get(k).copied().unwrap_or_else(|| if i < resident { self.rows.info(dropped + i) } else { appended[i - resident].cells[INFO].info().expect("checked above") })
        };
        let position = |k: &RowKey| {
            self.rows.position(k).filter(|&p| p >= dropped).map(|p| p - dropped).or_else(|| appended.iter().position(|row| &row.key == k).map(|j| resident + j))
        };
        super::valid::tree(resident + appended.len(), key, info, position)
    }
}

impl TableModel {
    fn commit(&mut self, d: &TableModelDelta) -> Result<(), DeltaError> {
        if let Some(h) = d.hour {
            self.hour = h;
        }
        self.spec.change(&d.spec)
    }
}

