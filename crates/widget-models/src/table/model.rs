use std::sync::Arc;

use scene_style::Density;
use widget_data::model::{Codec, CodecError, Column, DeltaError, Log, LogDelta, Model, Paint, Reader, RowKey, Spec, Table, TableDelta, Writer};
use widget_data::value::{Bound, Direction, Reason};
use widget_data::{Art, Fixed, Format, Ratio, Text, TextValue, Value};

use super::codec::*;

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

const KINDS: &[Kind] = &[
    Kind::Figure,
    Kind::OutOf,
    Kind::Track,
    Kind::Share,
    Kind::TwoWay,
    Kind::Shaded,
    Kind::Skill,
    Kind::Text,
    Kind::Who,
    Kind::Flags,
    Kind::Icons,
    Kind::Date,
    Kind::WinRate,
    Kind::Status,
    Kind::Action,
    Kind::Pair,
    Kind::Mark,
];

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

    pub fn decorative(self) -> bool {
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

const TONES: &[Tone] = &[Tone::Plain, Tone::Secondary, Tone::Muted, Tone::Accent, Tone::Positive, Tone::Negative, Tone::Warning, Tone::Grey];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Narrow {
    #[default]
    Keep,
    Hide,
    Primary,
    Total,
}

const NARROWS: &[Narrow] = &[Narrow::Keep, Narrow::Hide, Narrow::Primary, Narrow::Total];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Width {
    #[default]
    Auto,
    Slim,
    Text,
    Wide,
    Cut,
}

const WIDTHS: &[Width] = &[Width::Auto, Width::Slim, Width::Text, Width::Wide, Width::Cut];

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

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Look {
    pub kind: Kind,
    pub priority: u16,
    pub pinned: bool,
    pub hideable: bool,
    pub sortable: bool,
    pub bars: bool,
    pub hidden: bool,
    pub optional: bool,
    pub led: bool,
    pub short: Option<Arc<str>>,
    pub widest: Arc<[Arc<str>]>,
    pub unit: Option<Arc<str>>,
    pub tone: Tone,
    pub head: Option<HeadGroup>,
    pub narrow: Narrow,
    pub width: Width,
    pub grow: bool,
    pub names: bool,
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
            hidden: false,
            optional: false,
            led: false,
            short: None,
            widest: Arc::from([]),
            unit: None,
            tone: Tone::Plain,
            head: None,
            narrow: Narrow::Keep,
            width: Width::Auto,
            grow: kind.grows(),
            names: matches!(kind, Kind::Who | Kind::Flags),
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

const ORDERS: &[Order] = &[Order::Sorted, Order::Product, Order::ProductTies, Order::Stored];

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

const RANKS: &[Ranks] = &[Ranks::Off, Ranks::On, Ranks::Markers];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum BarsMode {
    Off,
    #[default]
    Sorted,
    All,
}

const BARS: &[BarsMode] = &[BarsMode::Off, BarsMode::Sorted, BarsMode::All];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum NarrowMode {
    #[default]
    Hide,
    Scroll,
}

const NARROW_MODES: &[NarrowMode] = &[NarrowMode::Hide, NarrowMode::Scroll];

const DENSITIES: &[Density] = &[Density::Compact, Density::Normal, Density::Comfortable];
const DIRECTIONS: &[Direction] = &[Direction::Ascending, Direction::Descending];

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Group {
    pub key: Arc<str>,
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

pub const FEEDS: &[Feed] = &[Feed::Day, Feed::Cards];

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Empty {
    pub message: Arc<str>,
    pub unavailable: bool,
    pub unfiltered: Option<Arc<str>>,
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
    pub media: bool,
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
            looks: Arc::from([]),
            sort: None,
            order: Order::Sorted,
            ranks: Ranks::Off,
            density: scene_style::CONTROL_DENSITY,
            bars: BarsMode::Sorted,
            narrow: NarrowMode::Hide,
            media: false,
            head: true,
            top: None,
            groups: Arc::from([]),
            panes: Arc::from([]),
            log: None,
            gaps: Arc::from([]),
            followed: None,
            emphasis: true,
            warnings: Arc::from([]),
            empty: None,
            refused: None,
            end_note: None,
            title: None,
            paged: None,
            noun: None,
            foot_unit: None,
            drill: None,
            total: None,
            counts: Arc::from([]),
            picks: None,
            stored: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TipTone {
    Default,
    Positive,
    Negative,
    Muted,
}

const TIP_TONES: &[TipTone] = &[TipTone::Default, TipTone::Positive, TipTone::Negative, TipTone::Muted];

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TipFigure {
    Value(Value, Format),
    Text(TextValue),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TipLine {
    pub label: Arc<str>,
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

const RESTATES_COLUMN: u8 = 0;
const RESTATES_NOTE: u8 = RESTATES_COLUMN + 1;
const RESTATES_SUB: u8 = RESTATES_NOTE + 1;

impl Restates {
    fn encode(&self, w: &mut Writer) {
        match self {
            Restates::Column(column) => {
                w.u8(RESTATES_COLUMN);
                w.str(column);
            }
            Restates::Note(column) => {
                w.u8(RESTATES_NOTE);
                w.str(column);
            }
            Restates::Sub => w.u8(RESTATES_SUB),
        }
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        match r.u8()? {
            RESTATES_COLUMN => Ok(Restates::Column(r.str()?)),
            RESTATES_NOTE => Ok(Restates::Note(r.str()?)),
            RESTATES_SUB => Ok(Restates::Sub),
            tag => Err(CodecError::BadTag(tag)),
        }
    }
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
        Self { label: label.into(), figure: TipFigure::Value(value, format), tone: TipTone::Default, indent: false, divider: false, strong: false, restates: None }
    }

    pub fn text(label: impl Into<Arc<str>>, text: TextValue) -> Self {
        Self { label: label.into(), figure: TipFigure::Text(text), tone: TipTone::Default, indent: false, divider: false, strong: false, restates: None }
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
            tips: Arc::from([]),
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
    pub alert: bool,
    pub strong: bool,
    pub note_tone: Tone,
    pub mark: Option<Tone>,
    pub band: Option<Band>,
    pub format: Option<Format>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BandPart {
    Single,
    First,
    Middle,
    Last,
}

const BAND_PARTS: &[BandPart] = &[BandPart::Single, BandPart::First, BandPart::Middle, BandPart::Last];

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
            split: Arc::from([]),
            tips: Arc::from([]),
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

pub const NO_DECIDED: &str = "No battles with known results.";
pub const RATE_TOO_LARGE: &str = "The battle counts are too large to give a rate.";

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

const STATUS_MARKS: &[StatusMark] = &[StatusMark::Dot, StatusMark::Outline, StatusMark::Fill, StatusMark::Half, StatusMark::Cross, StatusMark::Dash, StatusMark::Won, StatusMark::Lost];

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

const GLYPHS: &[Glyph] = &[Glyph::Helmet, Glyph::Place, Glyph::Loss, Glyph::Transfer];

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
    Figure(Box<Figure>),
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
    pub fn figure(&self) -> Option<&Figure> {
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

    pub fn matches(&self, kind: Kind) -> bool {
        matches!(
            (self, kind),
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
        let worded = matches!(look.kind, Kind::Text | Kind::Who | Kind::Date | Kind::Status | Kind::Pair | Kind::Flags);
        let counted = matches!(look.kind, Kind::Figure | Kind::OutOf | Kind::Track | Kind::Share);
        if column == INFO + 1 || look.pinned || !(worded || counted) {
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
        use std::collections::HashMap;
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

impl Codec for Kind {
    fn encode(&self, w: &mut Writer) {
        put_tag(w, KINDS, self);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        read_tag(r, KINDS)
    }
}

impl Codec for Part {
    fn encode(&self, w: &mut Writer) {
        w.str(&self.label);
        opt_str(w, &self.operator);
        w.opt(&self.missing, |w, m| m.encode(w));
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(Part { label: r.str()?, operator: read_opt_str(r)?, missing: r.opt(Reason::decode)? })
    }
}

impl Codec for HeadGroup {
    fn encode(&self, w: &mut Writer) {
        match self {
            HeadGroup::ShortOver => w.u8(0),
            HeadGroup::Pair(a, b) => {
                w.u8(1);
                w.str(a);
                w.str(b);
            }
            HeadGroup::Parts(p) => {
                w.u8(u8::MAX);
                list(w, p);
            }
        }
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(match r.u8()? {
            0 => HeadGroup::ShortOver,
            1 => HeadGroup::Pair(r.str()?, r.str()?),
            u8::MAX => HeadGroup::Parts(arc_list(r)?),
            t => return Err(CodecError::BadTag(t)),
        })
    }
}

impl Codec for Look {
    fn encode(&self, w: &mut Writer) {
        self.kind.encode(w);
        put_u16(w, self.priority);
        for b in [self.pinned, self.hideable, self.sortable, self.bars, self.hidden, self.grow, self.names, self.optional, self.led] {
            w.bool(b);
        }
        opt_str(w, &self.short);
        w.list(&self.widest, |w, s| w.str(s));
        opt_str(w, &self.unit);
        put_tag(w, TONES, &self.tone);
        w.opt(&self.head, |w, h| h.encode(w));
        put_tag(w, NARROWS, &self.narrow);
        put_tag(w, WIDTHS, &self.width);
        w.opt(&self.icon, |w, a| a.encode(w));
        w.opt(&self.missing, |w, m| m.encode(w));
        w.opt(&self.partial, |w, m| m.encode(w));
        w.opt(&self.sort_by, |w, c| put_u16(w, *c));
        w.opt(&self.subject, |w, s| s.encode(w));
        opt_str(w, &self.inapplicable);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let kind = Kind::decode(r)?;
        let priority = u16_of(r)?;
        let (pinned, hideable, sortable, bars, hidden, grow, names, optional, led) = (r.bool()?, r.bool()?, r.bool()?, r.bool()?, r.bool()?, r.bool()?, r.bool()?, r.bool()?, r.bool()?);
        let short = read_opt_str(r)?;
        let widest = r.list(Reader::str)?.into();
        Ok(Look {
            kind,
            priority,
            pinned,
            hideable,
            sortable,
            bars,
            hidden,
            optional,
            led,
            short,
            grow,
            names,
            widest,
            unit: read_opt_str(r)?,
            tone: read_tag(r, TONES)?,
            head: r.opt(HeadGroup::decode)?,
            narrow: read_tag(r, NARROWS)?,
            width: read_tag(r, WIDTHS)?,
            icon: r.opt(Art::decode)?,
            missing: r.opt(Reason::decode)?,
            partial: r.opt(Reason::decode)?,
            sort_by: r.opt(u16_of)?,
            subject: r.opt(Subject::decode)?,
            inapplicable: read_opt_str(r)?,
        })
    }
}

impl Codec for Subject {
    fn encode(&self, w: &mut Writer) {
        w.opt(&self.art, |w, a| a.encode(w));
        w.opt(&self.flag, |w, a| a.encode(w));
        opt_str(w, &self.sub);
        opt_str(w, &self.short);
        opt_str(w, &self.mark);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(Subject { art: r.opt(Art::decode)?, flag: r.opt(Art::decode)?, sub: read_opt_str(r)?, short: read_opt_str(r)?, mark: read_opt_str(r)? })
    }
}

impl Codec for Group {
    fn encode(&self, w: &mut Writer) {
        w.str(&self.key);
        self.label.encode(w);
        w.i64(self.order);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(Group { key: r.str()?, label: TextValue::decode(r)?, order: r.i64()? })
    }
}

impl Codec for Pane {
    fn encode(&self, w: &mut Writer) {
        w.str(&self.key);
        self.title.encode(w);
        w.opt(&self.art, |w, a| a.encode(w));
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(Pane { key: r.str()?, title: TextValue::decode(r)?, art: r.opt(Art::decode)? })
    }
}

impl Codec for Gap {
    fn encode(&self, w: &mut Writer) {
        put_i32(w, self.first);
        put_i32(w, self.last);
        self.kind.encode(w);
        self.reason.encode(w);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(Gap { first: i32_of(r)?, last: i32_of(r)?, kind: widget_data::model::Darkness::decode(r)?, reason: Reason::decode(r)? })
    }
}

impl Codec for Empty {
    fn encode(&self, w: &mut Writer) {
        w.str(&self.message);
        w.bool(self.unavailable);
        w.opt(&self.unfiltered, |w, message| w.str(message));
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(Empty { message: r.str()?, unavailable: r.bool()?, unfiltered: r.opt(Reader::str)? })
    }
}

impl Codec for TableSpec {
    fn encode(&self, w: &mut Writer) {
        list(w, &self.looks);
        w.opt(&self.sort, |w, (c, d)| {
            put_u16(w, *c);
            put_tag(w, DIRECTIONS, d);
        });
        put_tag(w, ORDERS, &self.order);
        put_tag(w, RANKS, &self.ranks);
        put_tag(w, DENSITIES, &self.density);
        put_tag(w, BARS, &self.bars);
        put_tag(w, NARROW_MODES, &self.narrow);
        w.bool(self.media);
        w.bool(self.head);
        w.opt(&self.top, |w, t| put_u32(w, *t));
        list(w, &self.groups);
        list(w, &self.panes);
        w.opt(&self.log, |w, l| {
            w.bool(l.by_date);
            w.opt(&l.feed, |w, f| put_tag(w, FEEDS, f));
        });
        list(w, &self.gaps);
        w.opt(&self.followed, |w, k| k.encode(w));
        w.bool(self.emphasis);
        w.list(&self.warnings, |w, s| w.str(s));
        w.opt(&self.empty, |w, e| e.encode(w));
        w.opt(&self.refused, |w, why| why.encode(w));
        opt_str(w, &self.end_note);
        opt_str(w, &self.title);
        w.opt(&self.paged, |w, p| {
            w.u64(p.newer);
            w.u64(p.older);
        });
        w.opt(&self.noun, |w, (one, many)| {
            w.str(one);
            w.str(many);
        });
        opt_str(w, &self.foot_unit);
        w.opt(&self.drill, |w, d| d.encode(w));
        w.opt(&self.total, |w, t| t.encode(w));
        w.list(&self.counts, |w, (key, n)| {
            w.str(key);
            w.u64(*n);
        });
        opt_str(w, &self.picks);
        w.opt(&self.stored, |w, s| {
            w.str(&s.option);
            w.str(&s.reverse);
            w.bool(s.reversed);
            w.list(&s.columns, |w, (key, choice)| {
                w.str(key);
                w.str(choice);
            });
        });
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(TableSpec {
            looks: arc_list(r)?,
            sort: r.opt(|r| Ok((u16_of(r)?, read_tag(r, DIRECTIONS)?)))?,
            order: read_tag(r, ORDERS)?,
            ranks: read_tag(r, RANKS)?,
            density: read_tag(r, DENSITIES)?,
            bars: read_tag(r, BARS)?,
            narrow: read_tag(r, NARROW_MODES)?,
            media: r.bool()?,
            head: r.bool()?,
            top: r.opt(u32_of)?,
            groups: arc_list(r)?,
            panes: arc_list(r)?,
            log: r.opt(|r| Ok(LogLook { by_date: r.bool()?, feed: r.opt(|r| read_tag(r, FEEDS))? }))?,
            gaps: arc_list(r)?,
            followed: r.opt(RowKey::decode)?,
            emphasis: r.bool()?,
            warnings: r.list(Reader::str)?.into(),
            empty: r.opt(Empty::decode)?,
            refused: r.opt(widget_data::missing::Missing::decode)?,
            end_note: read_opt_str(r)?,
            title: read_opt_str(r)?,
            paged: r.opt(|r| Ok(Paged { newer: r.u64()?, older: r.u64()? }))?,
            noun: r.opt(|r| Ok((r.str()?, r.str()?)))?,
            foot_unit: read_opt_str(r)?,
            drill: r.opt(widget_data::Drillable::decode)?,
            total: r.opt(widget_data::frame::Total::decode)?,
            counts: r.list(|r| Ok((r.str()?, r.u64()?)))?.into(),
            picks: read_opt_str(r)?,
            stored: r.opt(|r| Ok(Stored { option: r.str()?, reverse: r.str()?, reversed: r.bool()?, columns: r.list(|r| Ok((r.str()?, r.str()?)))?.into() }))?,
        })
    }
}

impl Codec for TipFigure {
    fn encode(&self, w: &mut Writer) {
        match self {
            TipFigure::Value(v, f) => {
                w.bool(false);
                v.encode(w);
                f.encode(w);
            }
            TipFigure::Text(t) => {
                w.bool(true);
                t.encode(w);
            }
        }
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(if r.bool()? { TipFigure::Text(TextValue::decode(r)?) } else { TipFigure::Value(Value::decode(r)?, Format::decode(r)?) })
    }
}

impl Codec for TipLine {
    fn encode(&self, w: &mut Writer) {
        w.str(&self.label);
        self.figure.encode(w);
        put_tag(w, TIP_TONES, &self.tone);
        w.bool(self.indent);
        w.bool(self.divider);
        w.bool(self.strong);
        w.opt(&self.restates, |w, restates| restates.encode(w));
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(TipLine { label: r.str()?, figure: TipFigure::decode(r)?, tone: read_tag(r, TIP_TONES)?, indent: r.bool()?, divider: r.bool()?, strong: r.bool()?, restates: r.opt(Restates::decode)? })
    }
}

impl Codec for RowInfo {
    fn encode(&self, w: &mut Writer) {
        self.name.encode(w);
        w.opt(&self.parent, |w, k| k.encode(w));
        for b in [self.branch, self.open, self.total, self.muted, self.live] {
            w.bool(b);
        }
        w.opt(&self.group, |w, g| put_u16(w, *g));
        w.opt(&self.pane, |w, g| put_u16(w, *g));
        w.opt(&self.hour, |w, h| put_i32(w, *h));
        w.opt(&self.reveal, |w, h| put_i32(w, *h));
        w.opt(&self.detail, |w, d| {
            w.str(&d.detail);
            w.str(&d.name);
            w.str(&d.subject);
        });
        opt_str(w, &self.country);
        opt_str(w, &self.tip_title);
        opt_str(w, &self.tip_note);
        list(w, &self.tips);
        w.opt(&self.band, |w, names| w.list(names, |w, name| w.str(name)));
        w.opt(&self.collect, |w, c| {
            w.str(&c.into);
            w.str(&c.option);
        });
        w.opt(&self.fold, |w, fold| match fold {
            Fold::More(shown) => {
                w.u8(0);
                put_u16(w, *shown);
            }
            Fold::Fewer => w.u8(1),
        });
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let name = TextValue::decode(r)?;
        let parent = r.opt(RowKey::decode)?;
        let (branch, open, total, muted, live) = (r.bool()?, r.bool()?, r.bool()?, r.bool()?, r.bool()?);
        Ok(RowInfo {
            name,
            parent,
            branch,
            open,
            total,
            muted,
            live,
            group: r.opt(u16_of)?,
            pane: r.opt(u16_of)?,
            hour: r.opt(i32_of)?,
            reveal: r.opt(i32_of)?,
            detail: r.opt(|r| Ok(Detail { detail: r.str()?, name: r.str()?, subject: r.str()? }))?,
            country: read_opt_str(r)?,
            tip_title: read_opt_str(r)?,
            tip_note: read_opt_str(r)?,
            tips: arc_list(r)?,
            band: r.opt(|r| r.list(Reader::str).map(Arc::from))?,
            collect: r.opt(|r| Ok(Collect { into: r.str()?, option: r.str()? }))?,
            fold: r.opt(|r| match r.u8()? {
                0 => Ok(Fold::More(u16_of(r)?)),
                1 => Ok(Fold::Fewer),
                tag => Err(CodecError::BadTag(tag)),
            })?,
        })
    }
}

impl Codec for Who {
    fn encode(&self, w: &mut Writer) {
        self.name.encode(w);
        w.opt(&self.paint, |w, p| p.encode(w));
        w.opt(&self.art, |w, a| a.encode(w));
        opt_text(w, &self.note);
        w.opt(&self.sub, |w, s| s.encode(w));
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(Who { name: TextValue::decode(r)?, paint: r.opt(Paint::decode)?, art: r.opt(Art::decode)?, note: read_opt_text(r)?, sub: r.opt(TextValue::decode)? })
    }
}

impl Codec for Segment {
    fn encode(&self, w: &mut Writer) {
        self.share.encode(w);
        self.paint.encode(w);
        w.bool(self.hatched);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(Segment { share: Fixed::decode(r)?, paint: Paint::decode(r)?, hatched: r.bool()? })
    }
}

impl Codec for Figure {
    fn encode(&self, w: &mut Writer) {
        self.value.encode(w);
        for v in [&self.of, &self.bar, &self.sort] {
            w.opt(v, |w, v| v.encode(w));
        }
        w.opt(&self.paint, |w, p| p.encode(w));
        opt_text(w, &self.note);
        opt_text(w, &self.prefix);
        w.opt(&self.art, |w, a| a.encode(w));
        list(w, &self.split);
        list(w, &self.tips);
        w.bool(self.alert);
        w.bool(self.strong);
        put_tag(w, TONES, &self.note_tone);
        w.opt(&self.mark, |w, t| put_tag(w, TONES, t));
        w.opt(&self.band, |w, b| {
            put_tag(w, BAND_PARTS, &b.part);
            w.bool(b.label);
        });
        w.opt(&self.format, |w, f| f.encode(w));
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(Figure {
            value: Value::decode(r)?,
            of: r.opt(Value::decode)?,
            bar: r.opt(Value::decode)?,
            sort: r.opt(Value::decode)?,
            paint: r.opt(Paint::decode)?,
            note: read_opt_text(r)?,
            prefix: read_opt_text(r)?,
            art: r.opt(Art::decode)?,
            split: arc_list(r)?,
            tips: arc_list(r)?,
            alert: r.bool()?,
            strong: r.bool()?,
            note_tone: read_tag(r, TONES)?,
            mark: r.opt(|r| read_tag(r, TONES))?,
            band: r.opt(|r| Ok(Band { part: read_tag(r, BAND_PARTS)?, label: r.bool()? }))?,
            format: r.opt(Format::decode)?,
        })
    }
}

impl Codec for Icon {
    fn encode(&self, w: &mut Writer) {
        self.art.encode(w);
        text(w, &self.name);
        w.opt(&self.count, |w, c| put_u32(w, *c));
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(Icon { art: Art::decode(r)?, name: read_text(r)?, count: r.opt(u32_of)? })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CellTag {
    Info,
    Blank,
    Figure,
    Text,
    Who,
    Flags,
    Icons,
    IconsAbsent,
    Hour,
    WinRate,
    Status,
    Action,
    Pair,
    MarkArt,
    MarkTile,
    MarkGlyph,
    FlagsAbsent,
}

const CELL_TAGS: &[CellTag] = &[
    CellTag::Info,
    CellTag::Blank,
    CellTag::Figure,
    CellTag::Text,
    CellTag::Who,
    CellTag::Flags,
    CellTag::Icons,
    CellTag::IconsAbsent,
    CellTag::Hour,
    CellTag::WinRate,
    CellTag::Status,
    CellTag::Action,
    CellTag::Pair,
    CellTag::MarkArt,
    CellTag::MarkTile,
    CellTag::MarkGlyph,
    CellTag::FlagsAbsent,
];

impl Codec for TableCell {
    fn encode(&self, w: &mut Writer) {
        let t = match self {
            TableCell::Info(_) => CellTag::Info,
            TableCell::Blank => CellTag::Blank,
            TableCell::Figure(_) => CellTag::Figure,
            TableCell::Text(..) => CellTag::Text,
            TableCell::Who(_) => CellTag::Who,
            TableCell::Flags(FlagList::Listed(..)) => CellTag::Flags,
            TableCell::Flags(FlagList::Absent(_)) => CellTag::FlagsAbsent,
            TableCell::Icons(Icons::Listed(..)) => CellTag::Icons,
            TableCell::Icons(Icons::Absent(_)) => CellTag::IconsAbsent,
            TableCell::Hour(_) => CellTag::Hour,
            TableCell::WinRate(_) => CellTag::WinRate,
            TableCell::Status(_) => CellTag::Status,
            TableCell::Action(_) => CellTag::Action,
            TableCell::Pair(_) => CellTag::Pair,
            TableCell::Mark(Mark::Art(_)) => CellTag::MarkArt,
            TableCell::Mark(Mark::Tile(_)) => CellTag::MarkTile,
            TableCell::Mark(Mark::Glyph(_)) => CellTag::MarkGlyph,
        };
        put_tag(w, CELL_TAGS, &t);
        match self {
            TableCell::Info(i) => i.encode(w),
            TableCell::Blank => {}
            TableCell::Figure(f) => f.encode(w),
            TableCell::Text(t, n) => {
                t.encode(w);
                opt_text(w, n);
            }
            TableCell::Who(who) => who.encode(w),
            TableCell::Flags(FlagList::Listed(f, partial)) => {
                list(w, f);
                w.opt(partial, |w, r| r.encode(w));
            }
            TableCell::Flags(FlagList::Absent(v)) | TableCell::Icons(Icons::Absent(v)) => v.encode(w),
            TableCell::Icons(Icons::Listed(i, partial)) => {
                list(w, i);
                w.opt(partial, |w, r| r.encode(w));
            }
            TableCell::Hour(v) => v.encode(w),
            TableCell::WinRate(r) => {
                r.won.encode(w);
                r.lost.encode(w);
            }
            TableCell::Status(s) => {
                s.word.encode(w);
                put_tag(w, STATUS_MARKS, &s.mark);
                put_tag(w, TONES, &s.tone);
            }
            TableCell::Action(t) => text(w, t),
            TableCell::Pair(p) => {
                p.a.encode(w);
                p.b.encode(w);
                list(w, &p.split);
            }
            TableCell::Mark(Mark::Art(a) | Mark::Tile(a)) => a.encode(w),
            TableCell::Mark(Mark::Glyph(g)) => put_tag(w, GLYPHS, g),
        }
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(match read_tag(r, CELL_TAGS)? {
            CellTag::Info => TableCell::Info(Box::new(RowInfo::decode(r)?)),
            CellTag::Blank => TableCell::Blank,
            CellTag::Figure => TableCell::Figure(Box::new(Figure::decode(r)?)),
            CellTag::Text => TableCell::Text(TextValue::decode(r)?, read_opt_text(r)?),
            CellTag::Who => TableCell::Who(Box::new(Who::decode(r)?)),
            CellTag::Flags => TableCell::Flags(FlagList::Listed(arc_list(r)?, r.opt(Reason::decode)?)),
            CellTag::FlagsAbsent => TableCell::Flags(FlagList::Absent(Value::decode(r)?)),
            CellTag::Icons => TableCell::Icons(Icons::Listed(arc_list(r)?, r.opt(Reason::decode)?)),
            CellTag::IconsAbsent => TableCell::Icons(Icons::Absent(Value::decode(r)?)),
            CellTag::Hour => TableCell::Hour(Value::decode(r)?),
            CellTag::WinRate => TableCell::WinRate(Box::new(WinRate::new(Value::decode(r)?, Value::decode(r)?))),
            CellTag::Status => TableCell::Status(Box::new(Status { word: TextValue::decode(r)?, mark: read_tag(r, STATUS_MARKS)?, tone: read_tag(r, TONES)? })),
            CellTag::Action => TableCell::Action(read_text(r)?),
            CellTag::Pair => TableCell::Pair(Box::new(PairCell { a: Value::decode(r)?, b: Value::decode(r)?, split: arc_list(r)? })),
            CellTag::MarkArt => TableCell::Mark(Mark::Art(Art::decode(r)?)),
            CellTag::MarkTile => TableCell::Mark(Mark::Tile(Art::decode(r)?)),
            CellTag::MarkGlyph => TableCell::Mark(Mark::Glyph(read_tag(r, GLYPHS)?)),
        })
    }
}

impl Codec for Store {
    fn encode(&self, w: &mut Writer) {
        match self {
            Store::Keyed(t) => {
                w.bool(false);
                t.encode(w);
            }
            Store::Tail(l) => {
                w.bool(true);
                l.encode(w);
            }
        }
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(if r.bool()? { Store::Tail(Log::decode(r)?) } else { Store::Keyed(Table::decode(r)?) })
    }
}

impl Codec for StoreDelta {
    fn encode(&self, w: &mut Writer) {
        match self {
            StoreDelta::Keyed(d) => {
                w.u8(0);
                d.encode(w);
            }
            StoreDelta::Tail(d) => {
                w.u8(1);
                d.encode(w);
            }
            StoreDelta::Reset(s) => {
                w.u8(u8::MAX);
                s.encode(w);
            }
        }
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(match r.u8()? {
            0 => StoreDelta::Keyed(TableDelta::decode(r)?),
            1 => StoreDelta::Tail(LogDelta::decode(r)?),
            u8::MAX => StoreDelta::Reset(Store::decode(r)?),
            t => return Err(CodecError::BadTag(t)),
        })
    }
}

impl Codec for TableModel {
    fn encode(&self, w: &mut Writer) {
        put_i32(w, self.hour);
        self.spec.encode(w);
        self.rows.encode(w);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let hour = i32_of(r)?;
        let spec = TableSpec::decode(r)?;
        let rows = Store::decode(r)?;
        Ok(TableModel::new(hour, spec, rows))
    }
}

impl Codec for TableModelDelta {
    fn encode(&self, w: &mut Writer) {
        w.opt(&self.hour, |w, h| put_i32(w, *h));
        w.opt(&self.spec, |w, s| s.encode(w));
        w.opt(&self.rows, |w, d| d.encode(w));
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(TableModelDelta { hour: r.opt(i32_of)?, spec: r.opt(TableSpec::decode)?, rows: r.opt(StoreDelta::decode)? })
    }
}
